#![allow(
    clippy::unwrap_used,
    reason = "Test failures should identify the failing assertion or setup operation."
)]
use crate::{
    backend::{Backend, Request},
    domain::{Command, CommandError, Event, Inventory, Order, OrderLine, PaymentMethod, Product},
    error::{ExecuteError, Rejection, SettingsError, StorageError},
};
use sqlx::{Connection, SqliteConnection};
/// Remove the append-only guards so a test can damage recorded history.
pub(super) async fn allow_history_edits(connection: &mut SqliteConnection) {
    sqlx::raw_sql(
        "DROP TRIGGER inventory_events_no_update; DROP TRIGGER inventory_events_no_delete; DROP TRIGGER inventory_events_append; DROP TRIGGER inventory_commands_no_update; DROP TRIGGER inventory_commands_no_delete; DROP TRIGGER fiscal_events_no_update; DROP TRIGGER fiscal_events_no_delete;",
    )
    .execute(connection)
    .await
    .unwrap();
}
pub(super) async fn run_sql(backend: &Backend, sql: &'static str) -> Result<(), sqlx::Error> {
    sqlx::raw_sql(sql)
        .execute(&mut backend.state.lock().await.connection)
        .await
        .map(|_| ())
}
fn product() -> Product {
    Product {
        id: "p".into(),
        name: "Tea".into(),
        barcode: None,
        price: 100,
    }
}
pub(super) fn create() -> Command {
    Command::CreateProduct {
        product: product(),
        opening_quantity: 3,
    }
}
pub(super) fn request(id: &str, command: Command) -> Request {
    Request {
        operation_id: id.into(),
        command,
    }
}
pub(super) fn order() -> Command {
    Command::CommitOrder {
        id: "order".into(),
        lines: vec![OrderLine {
            product_id: "p".into(),
            name: "Tea".into(),
            unit_price: 100,
            quantity: 1,
        }],
        payment_method: PaymentMethod::Cash,
    }
}
#[test]
fn domain_batches_replay_and_invalid_commands_are_pure() {
    let mut inventory = Inventory::default();
    let batch = inventory.decide(&create(), 0).unwrap();
    assert_eq!(batch.len(), 2);
    for event in batch {
        inventory.apply(&event).unwrap();
    }
    assert_eq!(inventory.sequence(), 2);
    let before = inventory.clone();
    for delta in [0, -4, i64::MAX, i64::MIN] {
        assert!(
            Command::AdjustProductQuantity {
                product_id: "p".into(),
                delta,
                reason: None
            }
            .validate(&inventory)
            .is_err()
        );
        assert_eq!(inventory, before);
    }
    let mut invalid = product();
    invalid.id = "other".into();
    assert!(
        Command::CreateProduct {
            product: invalid,
            opening_quantity: 0
        }
        .validate(&inventory)
        .is_err()
    );
    let events = inventory.decide(&order(), 0).unwrap();
    for e in events {
        inventory.apply(&e).unwrap();
    }
    assert_eq!(inventory.quantity("p"), Some(2));
    let mut replay = Inventory::default();
    for event in before
        .decide(
            &Command::AdjustProductQuantity {
                product_id: "p".into(),
                delta: 1,
                reason: None,
            },
            0,
        )
        .unwrap()
    {
        assert!(replay.apply(&event).is_err());
    }
}
#[test]
fn quotes_and_amounts_are_validated_without_repricing() {
    let mut inventory = Inventory::default();
    for e in inventory.decide(&create(), 0).unwrap() {
        inventory.apply(&e).unwrap();
    }
    let mut lines = vec![OrderLine {
        product_id: "p".into(),
        name: "Tea".into(),
        unit_price: 100,
        quantity: 2,
    }];
    lines.first_mut().unwrap().unit_price = 1;
    assert!(
        inventory
            .decide(
                &Command::CommitOrder {
                    id: "o".into(),
                    lines: lines.clone(),
                    payment_method: PaymentMethod::Cash,
                },
                0
            )
            .is_err()
    );
    lines.first_mut().unwrap().unit_price = 100;
    lines.push(lines.first().unwrap().clone());
    assert!(
        inventory
            .decide(
                &Command::CommitOrder {
                    id: "o".into(),
                    lines,
                    payment_method: PaymentMethod::Cash,
                },
                0
            )
            .is_err()
    );
    assert!(
        inventory
            .decide(
                &Command::CommitOrder {
                    id: "o".into(),
                    lines: vec![],
                    payment_method: PaymentMethod::Cash,
                },
                0
            )
            .is_err()
    );
    let mut expensive = Inventory::default();
    let mut p = product();
    p.price = i64::MAX;
    for e in expensive
        .decide(
            &Command::CreateProduct {
                product: p.clone(),
                opening_quantity: 3,
            },
            0,
        )
        .unwrap()
    {
        expensive.apply(&e).unwrap();
    }
    assert!(
        expensive
            .decide(
                &Command::CommitOrder {
                    id: "o".into(),
                    lines: vec![OrderLine {
                        product_id: p.id,
                        name: p.name,
                        unit_price: p.price,
                        quantity: 2
                    }],
                    payment_method: PaymentMethod::Cash,
                },
                0
            )
            .is_err()
    );
}
#[tokio::test]
async fn durable_exact_retry_reopen_dedup_and_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let backend = Backend::open(&path).await.unwrap();
    let req = request("create", create());
    let receipt = backend.execute(req.clone()).await.unwrap();
    assert_eq!(receipt.events.len(), 2);
    assert_eq!(backend.execute(req.clone()).await.unwrap(), receipt);
    let conflicting = request("create", order());
    assert!(matches!(
        backend.execute(conflicting).await,
        Err(ExecuteError::OperationConflict)
    ));

    backend.execute(request("order", order())).await.unwrap();
    backend.set_dark_theme(true).await.unwrap();
    let before = backend.snapshot().await.unwrap();
    let history = backend.order_history(None).await.unwrap();
    assert_eq!(history.orders.len(), 1);
    run_sql(&backend, "DELETE FROM orders").await.unwrap();
    backend.rebuild_projections().await.unwrap();
    backend.rebuild_projections().await.unwrap();
    assert_eq!(backend.snapshot().await.unwrap(), before);
    assert_eq!(backend.order_history(None).await.unwrap(), history);
    drop(backend);
    let reopened = Backend::open(&path).await.unwrap();
    assert_eq!(reopened.execute(req).await.unwrap(), receipt);
    assert!(reopened.dark_theme().await.unwrap());
    assert!(!reopened.rebuilt_on_open());
    assert_eq!(reopened.snapshot().await.unwrap().quantity("p"), Some(2));
    let mut c = tokio::sync::MutexGuard::map(reopened.state.lock().await, |s| &mut s.connection);
    let count = sqlx::query_scalar!("SELECT count(*) FROM orders")
        .fetch_one(&mut *c)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let events = sqlx::query!(
        "SELECT typeof(payload) AS \"storage!: String\", json_valid(payload,8) AS \"valid!: i64\", json_extract(payload,'$.ProductCreated.name') AS \"name: String\" FROM inventory_events ORDER BY sequence"
    )
    .fetch_all(&mut *c)
    .await
    .unwrap();
    assert_eq!(events.len(), 3);
    assert!(
        events
            .iter()
            .all(|row| row.storage == "blob" && row.valid == 1)
    );
    assert_eq!(events.first().unwrap().name.as_deref(), Some("Tea"));
}
#[tokio::test]
async fn independent_writers_cannot_oversell() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let a = Backend::open(&path).await.unwrap();
    let b = Backend::open(&path).await.unwrap();
    a.execute(request(
        "create",
        Command::CreateProduct {
            product: product(),
            opening_quantity: 1,
        },
    ))
    .await
    .unwrap();
    let ra = request("a", order());
    let mut rb = request("b", order());
    if let Command::CommitOrder { id, .. } = &mut rb.command {
        *id = "second".into();
    }
    let (first, second) = tokio::join!(a.execute(ra), b.execute(rb));
    assert_eq!(usize::from(first.is_ok()) + usize::from(second.is_ok()), 1);
    let insufficient = Err(ExecuteError::Rejected(Rejection::Command(
        CommandError::InsufficientQuantity,
    )));
    assert!(first == insufficient || second == insufficient);
    assert_eq!(a.snapshot().await.unwrap().quantity("p"), Some(0));
    assert!(matches!(
        a.execute(request(
            "empty",
            Command::CommitOrder {
                id: "third".into(),
                lines: match order() {
                    Command::CommitOrder { lines, .. } => lines,
                    _ => vec![],
                },
                payment_method: PaymentMethod::Cash,
            }
        ))
        .await,
        Err(ExecuteError::Rejected(_))
    ));
}
#[tokio::test]
async fn failed_batch_rolls_back_events_index_and_identity() {
    let dir = tempfile::tempdir().unwrap();
    let b = Backend::open(dir.path().join("test.sqlite")).await.unwrap();
    // IGNORE reports success with zero rows, which must not pass as a write.
    for (action, target) in [
        ("ABORT,'injected failure'", "inventory_commands"),
        ("IGNORE", "inventory_commands"),
        ("IGNORE", "inventory_events"),
        ("ABORT,'injected failure'", "orders"),
        ("IGNORE", "orders"),
        ("ABORT,'injected failure'", "fiscal_events"),
        ("IGNORE", "fiscal_events"),
        ("ABORT,'injected failure'", "fiscal_status"),
        ("IGNORE", "fiscal_status"),
    ] {
        let (id, command) = if ["orders", "fiscal_events", "fiscal_status"].contains(&target) {
            // Committed on the first pass and read back as a retry on the second.
            b.execute(request("create", create())).await.unwrap();
            ("order", order())
        } else {
            ("create", create())
        };
        let before = b.snapshot().await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "CREATE TRIGGER inject BEFORE INSERT ON {target} BEGIN SELECT RAISE({action}); END;"
        )))
        .execute(&mut b.state.lock().await.connection)
        .await
        .unwrap();
        assert!(matches!(
            b.execute(request(id, command)).await,
            Err(ExecuteError::NotCommitted(StorageError::Corrupt(_)))
        ));
        run_sql(&b, "DROP TRIGGER inject").await.unwrap();
        assert_eq!(b.snapshot().await.unwrap(), before);
        assert_eq!(b.order_history(None).await.unwrap().orders, []);
        assert_eq!(b.fiscal_backlog().await.unwrap().cash_unconfirmed, 0);
        let mut state = b.state.lock().await;
        let events = sqlx::query_scalar!("SELECT count(*) FROM inventory_events")
            .fetch_one(&mut state.connection)
            .await
            .unwrap();
        assert_eq!(events, before.sequence());
        let commands = sqlx::query_scalar!("SELECT count(*) FROM inventory_commands")
            .fetch_one(&mut state.connection)
            .await
            .unwrap();
        assert_eq!(commands, i64::from(before.sequence() > 0));
        let intents = sqlx::query_scalar!("SELECT count(*) FROM fiscal_events")
            .fetch_one(&mut state.connection)
            .await
            .unwrap();
        assert_eq!(intents, 0);
    }
    let receipt = b.execute(request("order", order())).await.unwrap();
    assert_eq!(receipt.sequence, 3);
}
#[tokio::test]
async fn gaps_corrupt_and_unknown_payloads_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let b = Backend::open(&path).await.unwrap();
    b.execute(request("create", create())).await.unwrap();
    {
        let mut c = tokio::sync::MutexGuard::map(b.state.lock().await, |s| &mut s.connection);
        allow_history_edits(&mut c).await;
        sqlx::query!("UPDATE inventory_events SET sequence=3 WHERE sequence=2")
            .execute(&mut *c)
            .await
            .unwrap();
    }
    assert!(b.snapshot().await.is_err());
    assert!(b.rebuild_projections().await.is_err());
    assert!(Backend::open(&path).await.is_err());
    {
        let mut state = b.state.lock().await;
        let corrupt: &[u8] = b"not JSONB";
        sqlx::query!(
            "UPDATE inventory_events SET sequence=2, payload=? WHERE sequence=3",
            corrupt
        )
        .execute(&mut state.connection)
        .await
        .unwrap();
    }
    assert!(b.rebuild_projections().await.is_err());
    assert!(Backend::open(&path).await.is_err());
    for payload in ["{}", r#"{"UnknownEvent":{}}"#] {
        {
            let mut c = tokio::sync::MutexGuard::map(b.state.lock().await, |s| &mut s.connection);
            sqlx::query!(
                "UPDATE inventory_events SET sequence=2, payload=jsonb(?) WHERE sequence IN (2,3)",
                payload
            )
            .execute(&mut *c)
            .await
            .unwrap();
        }
        assert!(b.rebuild_projections().await.is_err());
        assert!(Backend::open(&path).await.is_err());
    }
}
#[tokio::test]
async fn invalid_recording_metadata_fails_closed() {
    for invalid_operation in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.sqlite");
        let b = Backend::open(&path).await.unwrap();
        b.execute(request("create", create())).await.unwrap();
        b.execute(request("order", order())).await.unwrap();
        {
            let mut state = b.state.lock().await;
            allow_history_edits(&mut state.connection).await;
            if invalid_operation {
                let mut tx = state
                    .connection
                    .begin_with("BEGIN IMMEDIATE")
                    .await
                    .unwrap();
                sqlx::query!("UPDATE inventory_commands SET id=' ' WHERE id='order'")
                    .execute(&mut *tx)
                    .await
                    .unwrap();
                sqlx::query!("UPDATE inventory_events SET operation_id=' ' WHERE sequence=3")
                    .execute(&mut *tx)
                    .await
                    .unwrap();
                tx.commit().await.unwrap();
            } else {
                sqlx::query!("UPDATE inventory_events SET occurred_at=0 WHERE sequence=3")
                    .execute(&mut state.connection)
                    .await
                    .unwrap();
            }
        }
        assert!(b.rebuild_projections().await.is_err());
        assert!(Backend::open(&path).await.is_err());
    }
}

#[test]
fn malformed_event_does_not_mutate() {
    let mut i = Inventory::default();
    let bad = Event::ProductQuantityAdjusted {
        product_id: "missing".into(),
        delta: 1,
        reason: None,
    };
    assert!(i.apply(&bad).is_err());
    assert_eq!(i, Inventory::default());
}

#[test]
fn historical_order_replay_does_not_revalidate_current_catalog_quotes() {
    let mut inventory = Inventory::default();
    for event in inventory.decide(&create(), 0).unwrap() {
        inventory.apply(&event).unwrap();
    }
    let events = inventory.decide(&order(), 1234).unwrap();
    let [Event::OrderCommitted(historical)] = events.as_slice() else {
        panic!("expected one order event");
    };
    assert_eq!(historical.created_at, 1234);
    // Model a future catalog edit without introducing that feature here.
    let mut edited = product();
    edited.price = 999;
    edited.name = "Renamed tea".into();
    let mut inventory = Inventory::default();
    let recreate = Command::CreateProduct {
        product: edited,
        opening_quantity: 3,
    };
    for event in inventory.decide(&recreate, 0).unwrap() {
        inventory.apply(&event).unwrap();
    }
    assert!(inventory.decide(&order(), 0).is_err());
    inventory
        .apply(&Event::OrderCommitted(historical.clone()))
        .unwrap();
    assert_eq!(inventory.quantity("p"), Some(2));
    let before = inventory.clone();
    let mut invalid = historical.clone();
    invalid.id = "bad".into();
    invalid.lines.first_mut().unwrap().quantity = 0;
    assert!(inventory.apply(&Event::OrderCommitted(invalid)).is_err());
    assert_eq!(inventory, before);
}

#[tokio::test]
async fn cached_commands_and_snapshot_reconcile_external_commits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.sqlite");
    let a = Backend::open(&path).await.unwrap();
    let b = Backend::open(&path).await.unwrap();
    a.execute(request("create", create())).await.unwrap();
    assert_eq!(a.state.lock().await.reloads, 0);
    assert_eq!(a.snapshot().await.unwrap().sequence(), 2);
    assert_eq!(a.state.lock().await.reloads, 0);
    b.execute(request("order", order())).await.unwrap();
    assert_eq!(b.state.lock().await.reloads, 1);
    assert_eq!(a.state.lock().await.inventory.sequence(), 2);
    assert_eq!(a.snapshot().await.unwrap().sequence(), 3);
    assert_eq!(a.state.lock().await.reloads, 1);
    assert_eq!(a.snapshot().await.unwrap(), b.snapshot().await.unwrap());
    assert_eq!(a.state.lock().await.reloads, 1);
    let receipt = b
        .execute(request(
            "adjust",
            Command::AdjustProductQuantity {
                product_id: "p".into(),
                delta: 1,
                reason: None,
            },
        ))
        .await
        .unwrap();
    assert_eq!(b.state.lock().await.reloads, 1);
    assert_eq!(a.state.lock().await.inventory.sequence(), 3);
    let mut command = order();
    if let Command::CommitOrder { id, .. } = &mut command {
        *id = "second".into();
    }
    let applied = a.execute(request("stale", command)).await.unwrap();
    assert_eq!(applied.sequence, receipt.sequence + 1);
    assert_eq!(a.state.lock().await.reloads, 2);
    assert_eq!(a.state.lock().await.inventory.sequence(), applied.sequence);
    assert_eq!(a.snapshot().await.unwrap(), b.snapshot().await.unwrap());
    assert_eq!(a.snapshot().await.unwrap().quantity("p"), Some(2));
}

#[tokio::test]
async fn failed_commit_does_not_publish_staged_cache_or_timestamp() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("commit.sqlite");
    let b = Backend::open(&path).await.unwrap();
    b.execute(request("create", create())).await.unwrap();
    let before = b.state.lock().await.inventory.clone();
    {
        let mut state = b.state.lock().await;
        // Violate the deferred linkage FK only at COMMIT, after all writes succeeded.
        sqlx::raw_sql("CREATE TRIGGER fail_commit AFTER INSERT ON inventory_commands BEGIN INSERT INTO inventory_events(sequence,payload,occurred_at,operation_id) VALUES(NEW.last_sequence+1,jsonb('{}'),0,'missing'); END;").execute(&mut state.connection).await.unwrap();
    }
    let req = request("order", order());
    assert!(matches!(
        b.execute(req.clone()).await,
        Err(ExecuteError::CommitUnknown(_))
    ));
    assert_eq!(b.state.lock().await.inventory, before);
    assert_eq!(b.snapshot().await.unwrap(), before);
    {
        let mut state = b.state.lock().await;
        sqlx::raw_sql("DROP TRIGGER fail_commit")
            .execute(&mut state.connection)
            .await
            .unwrap();
    }
    let receipt = b.execute(req.clone()).await.unwrap();
    assert_eq!(receipt.events.len(), 1);
    let envelope = receipt.events.first().unwrap();
    assert_eq!(envelope.operation_id, "order");
    assert!(envelope.occurred_at > 0);
    assert_eq!(envelope.sequence, 3);
    let history = b.order_history(None).await.unwrap();
    let recorded = history.orders.first().unwrap();
    assert_eq!(recorded.order.created_at, envelope.occurred_at);
    drop(b);
    let reopened = Backend::open(&path).await.unwrap();
    assert_eq!(reopened.execute(req).await.unwrap(), receipt);
}

#[tokio::test]
async fn company_details_validate_and_persist_independently() {
    use super::CompanyDetails;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.sqlite");
    let b = Backend::open(&path).await.unwrap();
    assert_eq!(
        b.load_company_details().await.unwrap(),
        CompanyDetails::default()
    );
    let details = CompanyDetails {
        business_name: "  Test shop  ".into(),
        tax_identifier: "TEST-ID".into(),
        address: "Test street".into(),
        contact: "test@example.invalid".into(),
    };
    let saved = b.save_company_details(&details).await.unwrap();
    assert_eq!(saved.business_name, "Test shop");
    b.set_dark_theme(true).await.unwrap();
    for index in 0..4 {
        let mut invalid = saved.clone();
        match index {
            0 => invalid.business_name = "x".repeat(201),
            1 => invalid.tax_identifier = "x".repeat(65),
            2 => invalid.address = "x".repeat(301),
            _ => invalid.contact = "x".repeat(201),
        }
        assert!(matches!(
            b.save_company_details(&invalid).await,
            Err(SettingsError::InvalidField { .. })
        ));
    }
    let mut invalid = saved.clone();
    invalid.contact = "bad\nline".into();
    assert!(matches!(
        b.save_company_details(&invalid).await,
        Err(SettingsError::InvalidField { .. })
    ));
    assert_eq!(b.load_company_details().await.unwrap(), saved);
    {
        let mut state = b.state.lock().await;
        sqlx::raw_sql("CREATE TRIGGER fail_settings BEFORE UPDATE ON app_settings BEGIN SELECT RAISE(ABORT,'failure'); END;").execute(&mut state.connection).await.unwrap();
    }
    assert!(
        b.save_company_details(&CompanyDetails::default())
            .await
            .is_err()
    );
    assert_eq!(b.load_company_details().await.unwrap(), saved);
    assert_eq!(b.snapshot().await.unwrap(), Inventory::default());
    drop(b);
    let reopened = Backend::open(&path).await.unwrap();
    assert_eq!(reopened.load_company_details().await.unwrap(), saved);
    assert!(reopened.dark_theme().await.unwrap());
}

#[test]
#[ignore = "Invoked only by the crash recovery parent with an isolated database"]
#[expect(
    clippy::branches_sharing_code,
    reason = "The uncommitted transaction must stay alive until the parent kills this process."
)]
fn crash_child() {
    let path = std::env::var_os("FACTUROX_TEST_DB").unwrap();
    let marker = std::env::var_os("FACTUROX_TEST_MARKER").unwrap();
    let committed = std::env::var_os("FACTUROX_TEST_COMMIT").is_some();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let b = Backend::open(std::path::PathBuf::from(path)).await.unwrap();
        b.execute(request("create", create())).await.unwrap();
        if committed {
            b.execute(request("order", order())).await.unwrap();
            std::fs::write(marker, b"ready").unwrap();
            std::future::pending::<()>().await;
        } else {
            // Every checkout write has run, including the intent, but not COMMIT.
            let mut state = b.state.lock().await;
            let cached = state.inventory.clone();
            let mut tx = state
                .connection
                .begin_with("BEGIN IMMEDIATE")
                .await
                .unwrap();
            let prepared = super::prepare(&mut tx, &cached, &request("order", order()))
                .await
                .unwrap();
            assert!(matches!(prepared, super::Prepared::Staged { .. }));
            std::fs::write(marker, b"ready").unwrap();
            std::future::pending::<()>().await;
        }
    });
}

#[test]
fn abrupt_process_termination_preserves_only_committed_batches() {
    for committed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crash.sqlite");
        let marker = dir.path().join("ready");
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["--ignored", "--exact", "backend::tests::crash_child"])
            .env("FACTUROX_TEST_DB", &path)
            .env("FACTUROX_TEST_MARKER", &marker);
        if committed {
            command.env("FACTUROX_TEST_COMMIT", "1");
        }
        let mut child = command.spawn().unwrap();
        let deadline = std::time::Instant::now()
            .checked_add(std::time::Duration::from_secs(10))
            .unwrap();
        while !marker.exists() && std::time::Instant::now() < deadline {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let ready = marker.exists();
        if child.try_wait().unwrap().is_none() {
            child.kill().unwrap();
        }
        child.wait().unwrap();
        assert!(ready, "child failed to reach crash checkpoint");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let b = Backend::open(&path).await.unwrap();
            let snapshot = b.snapshot().await.unwrap();
            assert_eq!(snapshot.sequence(), if committed { 3 } else { 2 });
            assert_eq!(snapshot.quantity("p"), Some(if committed { 2 } else { 3 }));
            let recorded = usize::from(committed);
            assert_eq!(b.order_history(None).await.unwrap().orders.len(), recorded);
            assert_eq!(
                b.fiscal_backlog().await.unwrap().cash_unconfirmed,
                i64::from(committed)
            );
            // The same request ends with one sale, one deduction and one intent.
            let receipt = b.execute(request("order", order())).await.unwrap();
            assert_eq!(receipt.sequence, 3);
            assert_eq!(b.snapshot().await.unwrap().quantity("p"), Some(2));
            assert_eq!(b.fiscal_backlog().await.unwrap().cash_unconfirmed, 1);
        });
    }
}

#[test]
fn order_totals_are_computed_and_checked() {
    let mut order = Order {
        id: "o".into(),
        lines: vec![OrderLine {
            product_id: "p".into(),
            name: "Tea".into(),
            unit_price: 100,
            quantity: 2,
        }],
        payment_method: PaymentMethod::Cash,
        created_at: 0,
    };
    assert_eq!(order.total().unwrap(), 200);
    order.lines.first_mut().unwrap().quantity = 3;
    order.lines.first_mut().unwrap().unit_price = 200;
    assert_eq!(order.total().unwrap(), 600);
    order.lines.first_mut().unwrap().unit_price = i64::MAX;
    assert!(order.total().is_err());
    order.lines.first_mut().unwrap().quantity = 1;
    let line = order.lines.first().unwrap().clone();
    order.lines.push(line);
    assert!(order.total().is_err());
}

#[tokio::test]
async fn write_lock_timeout_is_definitely_not_committed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("locked.sqlite");
    let a = Backend::open(&path).await.unwrap();
    let b = Backend::open(&path).await.unwrap();
    let mut blocker = a.state.lock().await;
    let tx = blocker
        .connection
        .begin_with("BEGIN IMMEDIATE")
        .await
        .unwrap();
    sqlx::raw_sql("PRAGMA busy_timeout=20")
        .execute(&mut b.state.lock().await.connection)
        .await
        .unwrap();
    assert!(matches!(
        b.execute(request("create", create())).await,
        Err(ExecuteError::NotCommitted(StorageError::Unavailable(_)))
    ));
    tx.rollback().await.unwrap();
    assert_eq!(b.snapshot().await.unwrap(), Inventory::default());
    b.execute(request("create", create())).await.unwrap();
}

#[tokio::test]
async fn recorded_history_rejects_edits() {
    let dir = tempfile::tempdir().unwrap();
    let b = Backend::open(dir.path().join("guard.sqlite"))
        .await
        .unwrap();
    b.execute(request("create", create())).await.unwrap();
    b.execute(request("order", order())).await.unwrap();
    for sql in [
        "UPDATE inventory_events SET occurred_at=0",
        "DELETE FROM inventory_events WHERE sequence=2",
        "INSERT OR REPLACE INTO inventory_events VALUES(2,jsonb('{}'),0,'create')",
        "INSERT INTO inventory_events VALUES(5,jsonb('{}'),0,'create')",
        "UPDATE inventory_commands SET command='{}'",
        "DELETE FROM inventory_commands",
        "INSERT OR REPLACE INTO inventory_commands VALUES('create','{}',1,2)",
        "UPDATE fiscal_events SET occurred_at=0",
        "DELETE FROM fiscal_events",
        "INSERT OR REPLACE INTO fiscal_events VALUES(1,jsonb('{}'),0)",
        "INSERT INTO fiscal_events VALUES(3,jsonb('{}'),0)",
    ] {
        let error = run_sql(&b, sql).await.unwrap_err().to_string();
        assert!(error.contains("append"), "{sql}: {error}");
    }
}

#[tokio::test]
async fn commands_and_events_must_match_on_open() {
    for damage in [
        // A whole tail batch, part of a batch, a lost command and a wrong range.
        "DELETE FROM fiscal_status; DELETE FROM orders; DELETE FROM inventory_events WHERE sequence=3",
        "DELETE FROM fiscal_status; DELETE FROM orders; DELETE FROM inventory_events WHERE sequence>1; DELETE FROM inventory_commands WHERE id='order'",
        "PRAGMA foreign_keys=OFF; DELETE FROM inventory_commands WHERE id='order'",
        "UPDATE inventory_commands SET last_sequence=9 WHERE id='order'",
        "UPDATE inventory_commands SET first_sequence=2 WHERE id='order'",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("damaged.sqlite");
        let b = Backend::open(&path).await.unwrap();
        b.execute(request("create", create())).await.unwrap();
        b.execute(request("order", order())).await.unwrap();
        allow_history_edits(&mut b.state.lock().await.connection).await;
        run_sql(&b, damage).await.unwrap();
        assert!(
            matches!(b.rebuild_projections().await, Err(StorageError::Corrupt(_))),
            "{damage}"
        );
        drop(b);
        assert!(
            matches!(Backend::open(&path).await, Err(StorageError::Corrupt(_))),
            "{damage}"
        );
    }
}

#[tokio::test]
async fn retries_compare_values_and_never_report_a_recorded_operation_as_unsaved() {
    let dir = tempfile::tempdir().unwrap();
    let b = Backend::open(dir.path().join("retry.sqlite"))
        .await
        .unwrap();
    let req = request("create", create());
    let receipt = b.execute(req.clone()).await.unwrap();
    allow_history_edits(&mut b.state.lock().await.connection).await;
    run_sql(
        &b,
        r#"UPDATE inventory_commands SET command='{"CreateProduct": {"opening_quantity": 3, "product": {"price": 100, "barcode": null, "name": "Tea", "id": "p"}}}'"#,
    )
    .await
    .unwrap();
    assert_eq!(b.execute(req.clone()).await.unwrap(), receipt);
    run_sql(
        &b,
        "UPDATE inventory_events SET payload=jsonb('{}') WHERE sequence=2",
    )
    .await
    .unwrap();
    assert!(matches!(
        b.execute(req.clone()).await,
        Err(ExecuteError::RecordedUnreadable(StorageError::Corrupt(_)))
    ));
    run_sql(&b, "UPDATE inventory_commands SET command='{}'")
        .await
        .unwrap();
    assert!(matches!(
        b.execute(req).await,
        Err(ExecuteError::RecordedUnreadable(StorageError::Corrupt(_)))
    ));
}

#[tokio::test]
async fn damaged_order_index_is_rebuilt_on_open_and_reported() {
    for damage in [
        "DELETE FROM orders",
        "UPDATE orders SET id='other'",
        "INSERT INTO orders(sequence,id) VALUES(1,'extra')",
        "DELETE FROM fiscal_status",
        "UPDATE fiscal_status SET stage='authorized'",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.sqlite");
        let a = Backend::open(&path).await.unwrap();
        a.execute(request("create", create())).await.unwrap();
        let stale = Backend::open(&path).await.unwrap();
        a.execute(request("order", order())).await.unwrap();
        let expected = a.order_history(None).await.unwrap();
        run_sql(&a, damage).await.unwrap();
        // A running backend reloading after another writer does not repair.
        assert!(matches!(
            stale.execute(request("second", order())).await,
            Err(ExecuteError::NotCommitted(StorageError::Corrupt(_)))
        ));
        let reopened = Backend::open(&path).await.unwrap();
        assert!(reopened.rebuilt_on_open());
        assert_eq!(reopened.order_history(None).await.unwrap(), expected);
        assert_eq!(reopened.fiscal_backlog().await.unwrap().cash_unconfirmed, 1);
        assert!(!Backend::open(&path).await.unwrap().rebuilt_on_open());
    }
}

#[tokio::test]
async fn duplicate_order_ids_are_rejected_and_corrupt_in_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("duplicate.sqlite");
    let b = Backend::open(&path).await.unwrap();
    b.execute(request("create", create())).await.unwrap();
    b.execute(request("order", order())).await.unwrap();
    assert_eq!(
        b.execute(request("second", order())).await,
        Err(ExecuteError::Rejected(Rejection::DuplicateOrder))
    );
    assert_eq!(b.snapshot().await.unwrap().quantity("p"), Some(2));
    run_sql(
        &b,
        "BEGIN; INSERT INTO inventory_events SELECT 4,payload,occurred_at,'second' FROM inventory_events WHERE sequence=3; INSERT INTO inventory_commands SELECT 'second',command,4,4 FROM inventory_commands WHERE id='order'; INSERT INTO fiscal_events SELECT 2,payload,occurred_at FROM fiscal_events; COMMIT;",
    )
    .await
    .unwrap();
    drop(b);
    assert!(matches!(
        Backend::open(&path).await,
        Err(StorageError::Corrupt(_))
    ));
}

#[tokio::test]
async fn order_history_pages_cover_every_order_once_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let b = Backend::open(dir.path().join("pages.sqlite"))
        .await
        .unwrap();
    let mut command = create();
    if let Command::CreateProduct {
        opening_quantity, ..
    } = &mut command
    {
        *opening_quantity = 100;
    }
    b.execute(request("create", command)).await.unwrap();
    assert_eq!(b.order_history(None).await.unwrap().orders, []);
    for index in 0..=super::ORDER_PAGE_SIZE {
        // Exactly one full page must not advertise an older one.
        if index == super::ORDER_PAGE_SIZE {
            let page = b.order_history(None).await.unwrap();
            assert_eq!(page.orders.len(), super::ORDER_PAGE_SIZE);
            assert_eq!(page.older_before, None);
        }
        let mut command = order();
        if let Command::CommitOrder { id, .. } = &mut command {
            *id = format!("order-{index}");
        }
        b.execute(request(&format!("op-{index}"), command))
            .await
            .unwrap();
    }
    let first = b.order_history(None).await.unwrap();
    assert_eq!(first.orders.len(), super::ORDER_PAGE_SIZE);
    let second = b.order_history(first.older_before).await.unwrap();
    assert_eq!(second.older_before, None);
    let sequences: Vec<_> = first
        .orders
        .iter()
        .chain(&second.orders)
        .map(|recorded| recorded.sequence)
        .collect();
    assert_eq!(sequences, (3..=53).rev().collect::<Vec<i64>>());
}

#[tokio::test]
async fn different_schema_is_incompatible_rather_than_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("schema.sqlite");
    let b = Backend::open(&path).await.unwrap();
    run_sql(&b, "UPDATE _sqlx_migrations SET checksum=x'00'")
        .await
        .unwrap();
    drop(b);
    assert!(matches!(
        Backend::open(&path).await,
        Err(StorageError::Incompatible(_))
    ));
}

#[tokio::test]
async fn payment_methods_survive_retry_reopen_and_rebuild() {
    for method in [PaymentMethod::Cash, PaymentMethod::Card, PaymentMethod::Mp] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("method.sqlite");
        let b = Backend::open(&path).await.unwrap();
        b.execute(request("create", create())).await.unwrap();
        let with_method = |method| {
            let mut command = order();
            if let Command::CommitOrder { payment_method, .. } = &mut command {
                *payment_method = method;
            }
            request("order", command)
        };
        let receipt = b.execute(with_method(method)).await.unwrap();
        drop(b);
        let b = Backend::open(&path).await.unwrap();
        b.rebuild_projections().await.unwrap();
        assert_eq!(b.execute(with_method(method)).await.unwrap(), receipt);
        let other = if method == PaymentMethod::Cash {
            PaymentMethod::Card
        } else {
            PaymentMethod::Cash
        };
        assert_eq!(
            b.execute(with_method(other)).await,
            Err(ExecuteError::OperationConflict)
        );
        let history = b.order_history(None).await.unwrap();
        assert_eq!(history.orders.len(), 1);
        let recorded = &history.orders.first().unwrap().order;
        assert_eq!(recorded.payment_method, method);
        assert_eq!(recorded.total(), Ok(100));
        assert_eq!(b.snapshot().await.unwrap().quantity("p"), Some(2));
    }
}

#[tokio::test]
async fn free_items_need_a_positive_order_total() {
    let dir = tempfile::tempdir().unwrap();
    let b = Backend::open(dir.path().join("free.sqlite")).await.unwrap();
    b.execute(request("create", create())).await.unwrap();
    b.execute(request(
        "free",
        Command::CreateProduct {
            product: Product {
                id: "free".into(),
                name: "Sample".into(),
                barcode: None,
                price: 0,
            },
            opening_quantity: 5,
        },
    ))
    .await
    .unwrap();
    let free = OrderLine {
        product_id: "free".into(),
        name: "Sample".into(),
        unit_price: 0,
        quantity: 1,
    };
    let before = b.snapshot().await.unwrap();
    let only_free = Command::CommitOrder {
        id: "only-free".into(),
        lines: vec![free.clone()],
        payment_method: PaymentMethod::Card,
    };
    assert_eq!(
        b.execute(request("only-free", only_free)).await,
        Err(ExecuteError::Rejected(Rejection::Command(
            CommandError::NonPositiveTotal
        )))
    );
    assert_eq!(b.snapshot().await.unwrap(), before);
    assert_eq!(b.order_history(None).await.unwrap().orders, []);
    let mut mixed = order();
    if let Command::CommitOrder { lines, .. } = &mut mixed {
        lines.push(free);
    }
    b.execute(request("mixed", mixed)).await.unwrap();
    let after = b.snapshot().await.unwrap();
    assert_eq!(after.quantity("free"), Some(4));
    assert_eq!(after.quantity("p"), Some(2));
}

#[tokio::test]
async fn adjustment_reasons_are_limited_for_commands_but_not_replay() {
    let dir = tempfile::tempdir().unwrap();
    let b = Backend::open(dir.path().join("reason.sqlite"))
        .await
        .unwrap();
    b.execute(request("create", create())).await.unwrap();
    let adjust = |reason: Option<String>| Command::AdjustProductQuantity {
        product_id: "p".into(),
        delta: 1,
        reason,
    };
    for reason in ["", " ", " Damaged", "bad\nline", &"ñ".repeat(201)] {
        assert_eq!(
            b.execute(request("bad", adjust(Some(reason.into())))).await,
            Err(ExecuteError::Rejected(Rejection::Command(
                CommandError::InvalidReason
            )))
        );
        // Already recorded facts stay readable if the command rule changes.
        let mut inventory = b.snapshot().await.unwrap();
        inventory
            .apply(&Event::ProductQuantityAdjusted {
                product_id: "p".into(),
                delta: 1,
                reason: Some(reason.into()),
            })
            .unwrap();
    }
    assert_eq!(b.snapshot().await.unwrap().quantity("p"), Some(3));
    for (id, reason) in [("none", None), ("longest", Some("ñ".repeat(200)))] {
        b.execute(request(id, adjust(reason))).await.unwrap();
    }
    assert_eq!(b.snapshot().await.unwrap().quantity("p"), Some(5));
}

#[tokio::test]
async fn every_payment_method_records_exactly_one_intent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("intent.sqlite");
    let b = Backend::open(&path).await.unwrap();
    b.execute(request("create", create())).await.unwrap();
    assert_eq!(
        b.fiscal_backlog().await.unwrap(),
        super::FiscalBacklog::default()
    );
    let mut first_at = None;
    for (method, cash_unconfirmed, queued) in [
        (PaymentMethod::Cash, 1, 0),
        (PaymentMethod::Card, 1, 1),
        (PaymentMethod::Mp, 1, 2),
    ] {
        let name = format!("{method:?}");
        let checkout = request(
            &name,
            match order() {
                Command::CommitOrder { lines, .. } => Command::CommitOrder {
                    id: name.clone(),
                    lines,
                    payment_method: method,
                },
                other => other,
            },
        );
        let receipt = b.execute(checkout.clone()).await.unwrap();
        assert_eq!(b.execute(checkout).await.unwrap(), receipt);
        let recorded_at = receipt.events.first().unwrap().occurred_at;
        let expected = super::FiscalBacklog {
            queued,
            cash_unconfirmed,
            rejected: 0,
            corrections: 0,
            oldest_at: Some(*first_at.get_or_insert(recorded_at)),
        };
        assert_eq!(b.fiscal_backlog().await.unwrap(), expected);
    }
    let before = b.fiscal_backlog().await.unwrap();
    // A rejected sale (no stock left) leaves no obligation behind.
    assert!(b.execute(request("rejected", order())).await.is_err());
    b.rebuild_projections().await.unwrap();
    drop(b);
    let reopened = Backend::open(&path).await.unwrap();
    assert!(!reopened.rebuilt_on_open());
    assert_eq!(reopened.fiscal_backlog().await.unwrap(), before);
}

#[tokio::test]
async fn intents_must_match_orders_on_open() {
    for damage in [
        "DELETE FROM fiscal_status; DELETE FROM fiscal_events",
        "INSERT INTO fiscal_events SELECT 2,payload,occurred_at FROM fiscal_events",
        r#"UPDATE fiscal_events SET payload=jsonb('{"Invoice":{"order_id":"other","fact":"IntentRecorded"}}')"#,
        "UPDATE fiscal_events SET payload=jsonb('{}')",
        "UPDATE fiscal_events SET payload=x'00ff'",
        "UPDATE fiscal_events SET occurred_at=0",
        "DELETE FROM fiscal_status; UPDATE fiscal_events SET sequence=2",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("intents.sqlite");
        let b = Backend::open(&path).await.unwrap();
        b.execute(request("create", create())).await.unwrap();
        b.execute(request("order", order())).await.unwrap();
        allow_history_edits(&mut b.state.lock().await.connection).await;
        run_sql(&b, damage).await.unwrap();
        // Lost obligations are corruption, never something a rebuild may invent.
        assert!(
            matches!(b.rebuild_projections().await, Err(StorageError::Corrupt(_))),
            "{damage}"
        );
        drop(b);
        assert!(
            matches!(Backend::open(&path).await, Err(StorageError::Corrupt(_))),
            "{damage}"
        );
    }
}

#[tokio::test]
async fn return_retry_and_rebuild_preserve_disposition_and_balance() {
    use crate::domain::ReturnLine;

    let dir = tempfile::tempdir().expect("temporary database directory");
    let path = dir.path().join("returns.sqlite");
    let backend = Backend::open(&path).await.expect("open temporary database");
    backend
        .execute(request("create", create()))
        .await
        .expect("create product with stock");
    let Command::CommitOrder {
        id,
        mut lines,
        payment_method,
    } = order()
    else {
        panic!("expected a sale fixture");
    };
    for line in &mut lines {
        line.quantity = 3;
    }
    backend
        .execute(request(
            "sale",
            Command::CommitOrder {
                id,
                lines,
                payment_method,
            },
        ))
        .await
        .expect("commit sale");
    let command = Command::RecordReturn {
        id: "return-1".into(),
        order_id: "order".into(),
        lines: vec![ReturnLine {
            product_id: "p".into(),
            resaleable: 1,
            damaged: 1,
        }],
        reason: "Operator inspected the returned items".into(),
    };
    let receipt = backend
        .execute(request("return-op", command.clone()))
        .await
        .expect("record mixed return");
    assert_eq!(
        backend
            .execute(request("return-op", command))
            .await
            .expect("retry the same operation"),
        receipt
    );
    assert_eq!(
        backend
            .snapshot()
            .await
            .expect("read stock after retry")
            .quantity("p"),
        Some(1)
    );
    let before = backend
        .order_history(None)
        .await
        .expect("read order history before rebuild");
    let recorded = before.orders.first().expect("the committed sale is listed");
    let returned = recorded
        .returns
        .first()
        .expect("the return is linked to the sale");
    assert_eq!(recorded.returns.len(), 1);
    assert_eq!(recorded.returnable("p"), 1);
    assert_eq!(recorded.order.return_value(&returned.lines), Some(200));

    backend
        .rebuild_projections()
        .await
        .expect("rebuild projections");
    drop(backend);
    let reopened = Backend::open(&path)
        .await
        .expect("reopen database after rebuild");
    assert_eq!(
        reopened
            .order_history(None)
            .await
            .expect("read rebuilt history"),
        before
    );
    assert_eq!(
        reopened
            .snapshot()
            .await
            .expect("read replayed stock")
            .quantity("p"),
        Some(1)
    );
}

#[tokio::test]
async fn competing_returns_cannot_replenish_the_same_unit() {
    use crate::domain::ReturnLine;

    let dir = tempfile::tempdir().expect("temporary database directory");
    let path = dir.path().join("returns.sqlite");
    let a = Backend::open(&path).await.expect("open first writer");
    let b = Backend::open(&path).await.expect("open second writer");
    a.execute(request("create", create()))
        .await
        .expect("stock product");
    a.execute(request("sale", order()))
        .await
        .expect("sell one unit");

    let return_request = |id: &str| {
        request(
            id,
            Command::RecordReturn {
                id: id.into(),
                order_id: "order".into(),
                lines: vec![ReturnLine {
                    product_id: "p".into(),
                    resaleable: 1,
                    damaged: 0,
                }],
                reason: "Returned unopened".into(),
            },
        )
    };
    let (first, second) = tokio::join!(
        a.execute(return_request("first")),
        b.execute(return_request("second"))
    );
    let rejected = Err(ExecuteError::Rejected(Rejection::Command(
        CommandError::ExceedsReturnable,
    )));
    assert!(first.is_ok() && second == rejected || second.is_ok() && first == rejected);
    let winner = if first.is_ok() { "first" } else { "second" };
    let mut conflicting = return_request(winner);
    if let Command::RecordReturn { reason, .. } = &mut conflicting.command {
        *reason = "Different reason for the same operation".into();
    }
    assert_eq!(
        a.execute(conflicting).await,
        Err(ExecuteError::OperationConflict)
    );
    let page = a.order_history(None).await.expect("read recorded sale");
    let sale = page.orders.first().expect("committed sale in history");
    assert_eq!(sale.returns.len(), 1);
    assert_eq!(sale.returnable("p"), 0);
    assert_eq!(
        a.snapshot().await.expect("read stock").quantity("p"),
        Some(3)
    );
}

#[tokio::test]
async fn return_rolls_back_if_correction_cannot_be_recorded() {
    use crate::domain::ReturnLine;

    let dir = tempfile::tempdir().expect("temporary database directory");
    let path = dir.path().join("returns.sqlite");
    let backend = Backend::open(&path).await.expect("open database");
    backend
        .execute(request("create", create()))
        .await
        .expect("stock product");
    backend
        .execute(request("sale", order()))
        .await
        .expect("sell one unit");
    let history = backend
        .order_history(None)
        .await
        .expect("read original sale");
    let returned = request(
        "return-op",
        Command::RecordReturn {
            id: "return-1".into(),
            order_id: "order".into(),
            lines: vec![ReturnLine {
                product_id: "p".into(),
                resaleable: 1,
                damaged: 0,
            }],
            reason: "Returned unopened".into(),
        },
    );
    run_sql(&backend, "CREATE TRIGGER reject_correction BEFORE INSERT ON fiscal_events BEGIN SELECT RAISE(ABORT, 'injected correction failure'); END;")
        .await.expect("install correction write failure");
    assert!(backend.execute(returned.clone()).await.is_err());
    assert_eq!(
        backend
            .snapshot()
            .await
            .expect("read stock after rollback")
            .quantity("p"),
        Some(2)
    );
    drop(backend);
    let reopened = Backend::open(&path).await.expect("reopen after rollback");
    assert_eq!(
        reopened
            .order_history(None)
            .await
            .expect("read durable history"),
        history
    );
    assert_eq!(
        reopened
            .snapshot()
            .await
            .expect("read durable stock")
            .quantity("p"),
        Some(2)
    );
    run_sql(&reopened, "DROP TRIGGER reject_correction;")
        .await
        .expect("restore correction writes");
    reopened
        .execute(returned)
        .await
        .expect("retry rolled-back return");
    assert_eq!(
        reopened
            .snapshot()
            .await
            .expect("read replenished stock")
            .quantity("p"),
        Some(3)
    );
}

#[test]
fn debug_and_release_builds_use_different_folders() {
    assert_eq!(super::data_folder(true), "facturox-dev");
    assert_eq!(super::data_folder(false), "facturox");
}
