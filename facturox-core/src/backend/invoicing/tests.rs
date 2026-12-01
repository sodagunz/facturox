#![allow(
    clippy::unwrap_used,
    reason = "Test failures should identify the failing assertion or setup operation."
)]
use super::{super::tests as shared, *};
use crate::{
    domain::{Command, PaymentMethod},
    fake_arca::{FakeArca, FakeMode},
    fiscal::Authorization,
};
use std::path::Path;

/// The first order's position, after product creation and opening stock.
const ORDER: i64 = 3;

fn fake(directory: &Path, mode: FakeMode) -> FakeArca {
    FakeArca::new(directory.join("fake"), mode)
}
/// How many documents the fake service has issued.
fn issued(directory: &Path) -> usize {
    std::fs::read_dir(directory.join("fake")).map_or(0, Iterator::count)
}
async fn sell(backend: &Backend, id: &str, method: PaymentMethod) {
    let mut command = shared::order();
    if let Command::CommitOrder {
        id: order_id,
        payment_method,
        ..
    } = &mut command
    {
        *order_id = id.into();
        *payment_method = method;
    }
    backend.execute(shared::request(id, command)).await.unwrap();
}
async fn open_with_sale(directory: &Path, method: PaymentMethod) -> Backend {
    let backend = Backend::open(directory.join("db.sqlite")).await.unwrap();
    let create = shared::request("create", shared::create());
    backend.execute(create).await.unwrap();
    sell(&backend, "order", method).await;
    backend
}
async fn status(backend: &Backend) -> FiscalStatus {
    let mut rows = backend.fiscal_statuses(ORDER).await.unwrap();
    let (sequence, status) = rows.pop().unwrap();
    assert_eq!(sequence, ORDER);
    status
}
async fn fiscal_event_count(backend: &Backend) -> i64 {
    sqlx::query_scalar!("SELECT count(*) FROM fiscal_events")
        .fetch_one(&mut backend.state.lock().await.connection)
        .await
        .unwrap()
}
const fn is_authorized(status: &FiscalStatus) -> bool {
    matches!(
        status,
        FiscalStatus::Authorized(Authorization {
            source: AuthorizationSource::Fake,
            ..
        })
    )
}

#[tokio::test]
async fn card_and_mp_send_automatically_but_cash_needs_an_operator() {
    let dir = tempfile::tempdir().unwrap();
    let b = open_with_sale(dir.path(), PaymentMethod::Cash).await;
    sell(&b, "card", PaymentMethod::Card).await;
    sell(&b, "mp", PaymentMethod::Mp).await;
    let arca = fake(dir.path(), FakeMode::Approve);
    b.process_invoices(&arca).await.unwrap();
    b.process_invoices(&arca).await.unwrap();
    assert_eq!(issued(dir.path()), 2);
    // Cash is neither sent nor treated as handled. It stays visible.
    assert_eq!(status(&b).await, FiscalStatus::Pending { reason: None });
    let backlog = b.fiscal_backlog().await.unwrap();
    assert_eq!((backlog.queued, backlog.cash_unconfirmed), (0, 1));
    assert!(backlog.oldest_at.is_some());

    b.send_invoice(&arca, ORDER).await.unwrap();
    assert!(is_authorized(&status(&b).await));
    assert_eq!(b.fiscal_backlog().await.unwrap(), FiscalBacklog::default());
    // Neither another click nor another pass issues it again.
    b.send_invoice(&arca, ORDER).await.unwrap();
    b.process_invoices(&arca).await.unwrap();
    assert_eq!(issued(dir.path()), 3);
}

#[tokio::test]
async fn unclear_cash_requests_are_looked_up_but_never_resent_automatically() {
    let dir = tempfile::tempdir().unwrap();
    let b = open_with_sale(dir.path(), PaymentMethod::Cash).await;
    let timeout = fake(dir.path(), FakeMode::Timeout);
    b.send_invoice(&timeout, ORDER).await.unwrap();
    assert!(matches!(status(&b).await, FiscalStatus::Uncertain { .. }));
    assert_eq!(b.fiscal_backlog().await.unwrap().queued, 1);
    let approve = fake(dir.path(), FakeMode::Approve);
    for _ in 0..3 {
        b.process_invoices(&approve).await.unwrap();
    }
    // Looked up as never issued, so it waits for an operator again.
    assert!(matches!(
        status(&b).await,
        FiscalStatus::Pending { reason: Some(_) }
    ));
    assert_eq!(b.fiscal_backlog().await.unwrap().cash_unconfirmed, 1);
    assert_eq!(issued(dir.path()), 0);
}

#[tokio::test]
async fn lost_response_is_found_without_a_second_document() {
    let dir = tempfile::tempdir().unwrap();
    let b = open_with_sale(dir.path(), PaymentMethod::Card).await;
    b.process_invoices(&fake(dir.path(), FakeMode::LoseResponse))
        .await
        .unwrap();
    assert!(matches!(status(&b).await, FiscalStatus::Uncertain { .. }));
    // A failed lookup proves nothing. Repeating it adds no events.
    let before = fiscal_event_count(&b).await;
    for _ in 0..2 {
        b.process_invoices(&fake(dir.path(), FakeMode::Offline))
            .await
            .unwrap();
    }
    assert!(matches!(status(&b).await, FiscalStatus::Uncertain { .. }));
    assert_eq!(fiscal_event_count(&b).await, before);
    drop(b);
    let b = Backend::open(dir.path().join("db.sqlite")).await.unwrap();
    // Even an operator's click only looks up an open attempt.
    b.send_invoice(&fake(dir.path(), FakeMode::Approve), ORDER)
        .await
        .unwrap();
    assert!(is_authorized(&status(&b).await));
    assert_eq!(issued(dir.path()), 1);
}

#[tokio::test]
async fn unsent_and_unissued_requests_are_sent_again_once() {
    for mode in [FakeMode::Offline, FakeMode::Timeout] {
        let dir = tempfile::tempdir().unwrap();
        let b = open_with_sale(dir.path(), PaymentMethod::Mp).await;
        b.process_invoices(&fake(dir.path(), mode)).await.unwrap();
        assert_eq!(b.fiscal_backlog().await.unwrap().queued, 1);
        let approve = fake(dir.path(), FakeMode::Approve);
        for _ in 0..3 {
            b.process_invoices(&approve).await.unwrap();
        }
        assert!(is_authorized(&status(&b).await));
        assert_eq!(issued(dir.path()), 1);
    }
}

#[tokio::test]
async fn rejections_wait_for_an_operator() {
    let dir = tempfile::tempdir().unwrap();
    let b = open_with_sale(dir.path(), PaymentMethod::Card).await;
    b.process_invoices(&fake(dir.path(), FakeMode::Reject))
        .await
        .unwrap();
    let approve = fake(dir.path(), FakeMode::Approve);
    b.process_invoices(&approve).await.unwrap();
    let rejected = status(&b).await;
    assert!(matches!(rejected, FiscalStatus::Rejected { .. }));
    assert!(rejected.can_send_manually(PaymentMethod::Card));
    assert_eq!(b.fiscal_backlog().await.unwrap().rejected, 1);
    assert_eq!(issued(dir.path()), 0);
    b.send_invoice(&approve, ORDER).await.unwrap();
    assert!(is_authorized(&status(&b).await));
}

#[tokio::test]
async fn mismatched_lookup_blocks_resending_until_a_match_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let b = open_with_sale(dir.path(), PaymentMethod::Card).await;
    let mismatch = fake(dir.path(), FakeMode::Mismatch);
    b.process_invoices(&mismatch).await.unwrap();
    b.process_invoices(&mismatch).await.unwrap();
    let blocked = status(&b).await;
    assert!(matches!(blocked, FiscalStatus::NeedsAttention { .. }));
    assert!(!blocked.can_send_manually(PaymentMethod::Card));
    // "Not found" after conflicting evidence must not allow another request.
    let empty = FakeArca::new(dir.path().join("empty"), FakeMode::Approve);
    b.process_invoices(&empty).await.unwrap();
    b.send_invoice(&empty, ORDER).await.unwrap();
    assert_eq!(status(&b).await, blocked);
    assert!(!dir.path().join("empty").exists());
    b.process_invoices(&fake(dir.path(), FakeMode::Approve))
        .await
        .unwrap();
    assert!(is_authorized(&status(&b).await));
    assert_eq!(issued(dir.path()), 1);
}

#[tokio::test]
async fn nothing_is_sent_unless_the_request_is_saved_first() {
    let dir = tempfile::tempdir().unwrap();
    let b = open_with_sale(dir.path(), PaymentMethod::Card).await;
    let approve = fake(dir.path(), FakeMode::Approve);
    shared::run_sql(
        &b,
        "CREATE TRIGGER inject BEFORE UPDATE ON fiscal_status BEGIN SELECT RAISE(IGNORE); END;",
    )
    .await
    .unwrap();
    assert!(b.process_invoices(&approve).await.is_err());
    assert_eq!(issued(dir.path()), 0);
    assert_eq!(fiscal_event_count(&b).await, 1);
    // Let the request be saved, but not its result.
    shared::run_sql(
        &b,
        "DROP TRIGGER inject; CREATE TRIGGER inject BEFORE UPDATE ON fiscal_status WHEN NEW.stage='authorized' BEGIN SELECT RAISE(ABORT,'injected'); END;",
    )
    .await
    .unwrap();
    assert!(b.process_invoices(&approve).await.is_err());
    assert!(matches!(status(&b).await, FiscalStatus::Dispatching { .. }));
    assert_eq!(issued(dir.path()), 1);
    shared::run_sql(&b, "DROP TRIGGER inject").await.unwrap();
    b.process_invoices(&approve).await.unwrap();
    assert!(is_authorized(&status(&b).await));
    assert_eq!(issued(dir.path()), 1);
}

#[tokio::test]
async fn simultaneous_passes_issue_one_document_and_checkout_stays_available() {
    struct Slow(FakeArca, Backend);
    impl FiscalService for Slow {
        async fn authorize(&self, request: &FiscalRequest) -> AuthorizeOutcome {
            // No database lock is held during the call, so a sale can be saved.
            sell(&self.1, "during", PaymentMethod::Cash).await;
            self.0.authorize(request).await
        }
        async fn look_up(&self, request: &FiscalRequest) -> LookupOutcome {
            self.0.look_up(request).await
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let b = open_with_sale(dir.path(), PaymentMethod::Card).await;
    let slow = Slow(fake(dir.path(), FakeMode::Approve), b.clone());
    let other = b.clone();
    let (first, second) = tokio::join!(b.process_invoices(&slow), other.process_invoices(&slow));
    first.unwrap();
    second.unwrap();
    assert!(is_authorized(&status(&b).await));
    assert_eq!(issued(dir.path()), 1);
    assert_eq!(b.order_history(None).await.unwrap().orders.len(), 2);
}

#[tokio::test]
async fn statuses_survive_rebuild_and_history_shows_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let b = open_with_sale(dir.path(), PaymentMethod::Card).await;
    sell(&b, "cash", PaymentMethod::Cash).await;
    b.process_invoices(&fake(dir.path(), FakeMode::Approve))
        .await
        .unwrap();
    let history = b.order_history(None).await.unwrap();
    let backlog = b.fiscal_backlog().await.unwrap();
    let authorized: Vec<_> = history
        .orders
        .iter()
        .map(|recorded| is_authorized(&recorded.status))
        .collect();
    assert_eq!(authorized, [false, true]);
    shared::run_sql(&b, "UPDATE fiscal_status SET stage='rejected'")
        .await
        .unwrap();
    drop(b);
    let b = Backend::open(&path).await.unwrap();
    assert!(b.rebuilt_on_open());
    assert_eq!(b.order_history(None).await.unwrap(), history);
    assert_eq!(b.fiscal_backlog().await.unwrap(), backlog);

    // A release build refuses a database that contains fake approvals.
    let mut state = b.state.lock().await;
    let envelopes: Vec<EventEnvelope> = sqlx::query_as!(
        super::super::EventRow,
        "SELECT sequence, CASE WHEN json_valid(payload, 8) THEN json(payload) END AS \"payload?: String\", occurred_at, operation_id FROM inventory_events ORDER BY sequence"
    )
    .fetch_all(&mut state.connection)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.decode().unwrap())
    .collect();
    assert!(
        check_log(&mut state.connection, &envelopes, true)
            .await
            .is_ok()
    );
    assert!(matches!(
        check_log(&mut state.connection, &envelopes, false).await,
        Err(StorageError::Incompatible(_))
    ));
}

#[tokio::test]
async fn invalid_fiscal_steps_are_corrupt() {
    for payload in [
        r#"{"Invoice":{"order_id":"order","fact":"IntentRecorded"}}"#,
        r#"{"Invoice":{"order_id":"missing","fact":{"DispatchStarted":{"total":100}}}}"#,
        r#"{"Invoice":{"order_id":"order","fact":{"DispatchStarted":{"total":1}}}}"#,
        r#"{"Invoice":{"order_id":"order","fact":{"Rejected":{"attempt":1,"reason":"r"}}}}"#,
        r#"{"Invoice":{"order_id":"order","fact":{"Authorized":{"attempt":1,"code":"FAKE-1","source":"Fake"}}}}"#,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let b = open_with_sale(dir.path(), PaymentMethod::Card).await;
        sqlx::query("INSERT INTO fiscal_events VALUES(2,jsonb(?),0)")
            .bind(payload)
            .execute(&mut b.state.lock().await.connection)
            .await
            .unwrap();
        drop(b);
        assert!(
            matches!(
                Backend::open(dir.path().join("db.sqlite")).await,
                Err(StorageError::Corrupt(_))
            ),
            "{payload}"
        );
    }
}

/// Reports that it reached a checkpoint, then hangs until it is killed.
struct HangingArca {
    fake: FakeArca,
    marker: std::path::PathBuf,
    approve_first: bool,
}
impl FiscalService for HangingArca {
    async fn authorize(&self, request: &FiscalRequest) -> AuthorizeOutcome {
        if self.approve_first {
            self.fake.authorize(request).await;
        }
        std::fs::write(&self.marker, b"ready").unwrap();
        std::future::pending().await
    }
    fn look_up(&self, _: &FiscalRequest) -> impl Future<Output = LookupOutcome> + Send {
        std::future::ready(LookupOutcome::Unavailable("unexpected lookup".into()))
    }
}

#[test]
#[ignore = "Invoked only by the crash recovery parent with an isolated directory"]
fn crash_child() {
    let directory = std::path::PathBuf::from(std::env::var_os("FACTUROX_TEST_DIR").unwrap());
    let approve_first = std::env::var_os("FACTUROX_TEST_APPROVE").is_some();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let b = open_with_sale(&directory, PaymentMethod::Card).await;
        let arca = HangingArca {
            fake: fake(&directory, FakeMode::Approve),
            marker: directory.join("ready"),
            approve_first,
        };
        b.process_invoices(&arca).await.unwrap();
    });
}

#[test]
fn killed_during_a_request_never_issues_twice() {
    for approve_first in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("ready");
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["--ignored", "--exact"])
            .arg("backend::invoicing::tests::crash_child")
            .env("FACTUROX_TEST_DIR", dir.path());
        if approve_first {
            command.env("FACTUROX_TEST_APPROVE", "1");
        }
        let mut child = command.spawn().unwrap();
        let deadline = std::time::Instant::now()
            .checked_add(std::time::Duration::from_secs(10))
            .unwrap();
        while !marker.exists()
            && child.try_wait().unwrap().is_none()
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let ready = marker.exists();
        if child.try_wait().unwrap().is_none() {
            child.kill().unwrap();
        }
        child.wait().unwrap();
        assert!(ready, "child failed to reach crash checkpoint");
        assert_eq!(issued(dir.path()), usize::from(approve_first));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let b = Backend::open(dir.path().join("db.sqlite")).await.unwrap();
            assert!(matches!(status(&b).await, FiscalStatus::Dispatching { .. }));
            let approve = fake(dir.path(), FakeMode::Approve);
            // The first pass only looks the request up.
            b.process_invoices(&approve).await.unwrap();
            assert_eq!(is_authorized(&status(&b).await), approve_first);
            assert_eq!(issued(dir.path()), usize::from(approve_first));
            b.process_invoices(&approve).await.unwrap();
            assert!(is_authorized(&status(&b).await));
            assert_eq!(issued(dir.path()), 1);
            assert_eq!(b.snapshot().await.unwrap().quantity("p"), Some(2));
        });
    }
}

#[tokio::test]
async fn cash_credit_notes_require_an_issued_invoice() {
    for approve_first in [false, true] {
        let dir = tempfile::tempdir().expect("temporary database and fake service");
        let backend = open_with_sale(dir.path(), PaymentMethod::Cash).await;
        let arca = fake(dir.path(), FakeMode::Approve);
        if approve_first {
            backend
                .send_invoice(&arca, ORDER)
                .await
                .expect("issue original cash invoice");
        }
        let returned = shared::request(
            "return-op",
            Command::RecordReturn {
                id: "returned".into(),
                order_id: "order".into(),
                lines: vec![crate::domain::ReturnLine {
                    product_id: "p".into(),
                    resaleable: 1,
                    damaged: 0,
                }],
                reason: "Returned unopened".into(),
            },
        );
        backend
            .execute(returned.clone())
            .await
            .expect("record return");
        assert_eq!(
            backend
                .fake_credit_notes()
                .await
                .expect("read simulated notes")
                .contains("returned"),
            approve_first
        );
        if !approve_first {
            backend
                .process_invoices(&arca)
                .await
                .expect("automatic invoice pass");
            assert_eq!(issued(dir.path()), 0);
            assert!(
                backend
                    .fake_credit_notes()
                    .await
                    .expect("read simulated notes")
                    .is_empty()
            );
            backend
                .send_invoice(&arca, ORDER)
                .await
                .expect("issue original cash invoice");
        }
        let count = fiscal_event_count(&backend).await;
        backend
            .execute(returned)
            .await
            .expect("retry recorded return");
        assert_eq!(fiscal_event_count(&backend).await, count);
        drop(backend);
        let reopened = Backend::open(dir.path().join("db.sqlite"))
            .await
            .expect("replay the fiscal log");
        assert_eq!(
            reopened
                .fake_credit_notes()
                .await
                .expect("read durable notes"),
            [String::from("returned")].into()
        );
        assert_eq!(
            reopened
                .fiscal_backlog()
                .await
                .expect("read correction backlog")
                .corrections,
            0
        );
    }
}
