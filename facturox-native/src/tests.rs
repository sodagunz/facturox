use crate::{
    Draft,
    messages::Message,
    state::{App, Field},
    update::{pesos, total},
};
use facturox_core::{
    backend::{Receipt, Request},
    domain::{Command, CommandError, PaymentMethod, Product},
    error::{ExecuteError, Rejection, SettingsError, StorageError},
    fiscal::FiscalStatus,
};
fn pending() -> App {
    App {
        pending: Some(Request {
            operation_id: "operation".into(),

            command: Command::CommitOrder {
                id: "order".into(),
                lines: vec![],
                payment_method: PaymentMethod::Cash,
            },
        }),
        active: Some(1),
        ..App::default()
    }
}
fn stock(app: &mut App, product: Product) {
    let command = Command::CreateProduct {
        product,
        opening_quantity: 0,
    };
    for event in app.inventory.decide(&command, 0).unwrap() {
        app.inventory.apply(&event).unwrap();
    }
}
#[test]
fn catalog_search_is_local_independent_and_preserves_the_draft() {
    let product = Product {
        id: "p".into(),
        name: "Café".into(),
        barcode: Some("001234".into()),
        price: 100,
    };
    let mut app = App {
        inventory_search: "other inventory query".into(),
        ..App::default()
    };
    app.draft.add(&product).unwrap();
    stock(&mut app, product);
    let before = app.draft.lines.clone();
    assert_eq!(
        app.update(Message::Edit(Field::CatalogSearch, "CAFE 001".into()))
            .units(),
        0
    );
    assert_eq!(app.catalog_search, "CAFE 001");
    assert_eq!(app.inventory_search, "other inventory query");
    assert_eq!(app.draft.lines, before);
    assert_eq!(
        crate::product_search::filter(app.inventory.products(), &app.catalog_search).len(),
        1
    );
    assert_eq!(
        app.update(Message::Edit(Field::CatalogSearch, "no match".into()))
            .units(),
        0
    );
    assert_eq!(
        crate::product_search::filter(app.inventory.products(), &app.catalog_search),
        Vec::<&Product>::new()
    );
    assert_eq!(app.draft.lines, before);
    assert!(app.pending.is_none());
    assert!(app.active.is_none());
}

#[test]
fn inventory_search_is_local_and_preserves_other_editing_state() {
    let mut app = App {
        selected: Some("p".into()),
        delta: "2".into(),
        name: "Unsaved product".into(),
        ..App::default()
    };
    let task = app.update(Message::Edit(Field::InventorySearch, "cafe 001".into()));
    assert_eq!(task.units(), 0);
    assert_eq!(app.inventory_search, "cafe 001");
    assert_eq!(app.selected.as_deref(), Some("p"));
    assert_eq!(app.delta, "2");
    assert_eq!(app.name, "Unsaved product");
    assert!(app.pending.is_none());
    assert!(app.active.is_none());
    assert_eq!(app.inventory.sequence(), 0);
}

#[test]
fn selecting_another_product_clears_the_previous_adjustment() {
    let mut app = App {
        selected: Some("first".into()),
        delta: "-2".into(),
        reason: "Damaged".into(),
        ..App::default()
    };
    assert_eq!(app.update(Message::Select("second".into())).units(), 0);
    assert_eq!(app.selected.as_deref(), Some("second"));
    assert_eq!(app.delta, "");
    assert_eq!(app.reason, "");
}

#[test]
fn committed_batch_updates_frontend_once_without_reloading() {
    use facturox_core::domain::{EventEnvelope, Inventory};
    let command = Command::CreateProduct {
        product: Product {
            id: "p".into(),
            name: "Tea".into(),
            barcode: None,
            price: 100,
        },
        opening_quantity: 3,
    };
    let events = Inventory::default().decide(&command, 0).unwrap();
    let events = events
        .into_iter()
        .enumerate()
        .map(|(index, event)| EventEnvelope {
            sequence: i64::try_from(index).unwrap() + 1,
            operation_id: "operation".into(),
            occurred_at: 0,
            event,
        })
        .collect();
    let receipt = Receipt {
        sequence: 2,
        events,
    };
    let mut app = pending();
    app.pending.as_mut().unwrap().command = command;
    app.name = "Tea".into();
    assert_eq!(
        app.update(Message::Completed(
            1,
            "operation".into(),
            Ok(receipt.clone())
        ))
        .units(),
        0
    );
    assert_eq!(app.inventory.sequence(), 2);
    assert_eq!(app.inventory.quantity("p"), Some(3));
    assert!(app.pending.is_none());
    assert!(app.active.is_none());
    assert!(!app.stale);
    assert_eq!(app.name, "");
    assert_eq!(
        app.update(Message::Completed(1, "operation".into(), Ok(receipt)))
            .units(),
        0
    );
    assert_eq!(app.inventory.sequence(), 2);
}

#[tokio::test]
async fn uncertain_committed_response_retries_identical_request_exactly_once() {
    use crate::update::execute_with_recovery;
    use facturox_core::{backend::Backend, domain::OrderLine};
    let directory = tempfile::tempdir().unwrap();
    let backend = Backend::open(directory.path().join("test.sqlite"))
        .await
        .unwrap();
    backend
        .execute(Request {
            operation_id: "product".into(),
            command: Command::CreateProduct {
                product: Product {
                    id: "p".into(),
                    name: "Tea".into(),
                    barcode: None,
                    price: 100,
                },
                opening_quantity: 3,
            },
        })
        .await
        .unwrap();
    let request = Request {
        operation_id: "checkout".into(),
        command: Command::CommitOrder {
            id: "order".into(),
            lines: vec![OrderLine {
                product_id: "p".into(),
                name: "Tea".into(),
                unit_price: 100,
                quantity: 1,
            }],
            payment_method: PaymentMethod::Cash,
        },
    };
    let mut calls = 0;
    let receipt = execute_with_recovery(request.clone(), |actual| {
        assert_eq!(actual, request);
        calls += 1;
        let lose_response = calls == 1;
        let backend = backend.clone();
        async move {
            let receipt = backend.execute(actual).await?;
            if lose_response {
                Err(ExecuteError::CommitUnknown(
                    "response lost after commit".into(),
                ))
            } else {
                Ok(receipt)
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(calls, 2);
    let snapshot = backend.snapshot().await.unwrap();
    assert_eq!(backend.order_history(None).await.unwrap().orders.len(), 1);
    assert_eq!(snapshot.quantity("p"), Some(2));
    assert_eq!(snapshot.sequence(), receipt.sequence);
}

#[tokio::test]
async fn recovery_is_bounded_and_does_not_retry_definite_results() {
    use crate::update::execute_with_recovery;
    for (result, expected_calls) in [
        (Err(ExecuteError::CommitUnknown("disk".into())), 2),
        (
            Err(ExecuteError::NotCommitted(StorageError::Unavailable(
                "locked".into(),
            ))),
            2,
        ),
        (
            Err(ExecuteError::NotCommitted(StorageError::Corrupt(
                "bad".into(),
            ))),
            1,
        ),
        (
            Err(ExecuteError::Rejected(Rejection::Command(
                CommandError::EmptyOrder,
            ))),
            1,
        ),
        (Err(ExecuteError::OperationConflict), 1),
        (
            Ok(Receipt {
                sequence: 0,
                events: vec![],
            }),
            1,
        ),
    ] {
        let request = pending().pending.unwrap();
        let mut calls = 0;
        let actual = execute_with_recovery(request.clone(), |actual| {
            assert_eq!(actual, request);
            calls += 1;
            std::future::ready(result.clone())
        })
        .await;
        assert_eq!(actual, result);
        assert_eq!(calls, expected_calls);
    }
}

#[tokio::test]
async fn receipt_gap_automatically_synchronizes_and_never_restores_confirmed_draft() {
    use facturox_core::backend::Backend;
    let directory = tempfile::tempdir().unwrap();
    let backend = Backend::open(directory.path().join("test.sqlite"))
        .await
        .unwrap();
    let mut app = pending();
    app.backend = Some(backend.clone());
    let product = Product {
        id: "p".into(),
        name: "Tea".into(),
        barcode: None,
        price: 100,
    };
    backend
        .execute(Request {
            operation_id: "product".into(),
            command: Command::CreateProduct {
                product: product.clone(),
                opening_quantity: 3,
            },
        })
        .await
        .unwrap();
    app.draft.add(&product).unwrap();
    let request = app.pending.as_mut().unwrap();
    request.command = Command::CommitOrder {
        id: "order".into(),
        lines: app.draft.lines.clone(),
        payment_method: PaymentMethod::Cash,
    };
    let receipt = backend.execute(request.clone()).await.unwrap();
    // The frontend missed product creation, so the order receipt alone cannot apply.
    assert_eq!(
        app.update(Message::Completed(1, "operation".into(), Ok(receipt)))
            .units(),
        1
    );
    assert_eq!(
        app.draft.lines,
        Vec::<facturox_core::domain::OrderLine>::new()
    );
    assert!(app.pending.is_none());
    assert!(app.stale);
    assert!(!app.editable());
    let token = app.active.unwrap();
    assert_eq!(app.update(Message::Checkout).units(), 0);
    let inventory = backend.snapshot().await.unwrap();
    let history = backend.order_history(None).await.unwrap();
    let backlog = backend.fiscal_backlog().await.unwrap();
    let _ = app.update(Message::Synchronized(
        token,
        Ok((inventory, history, backlog)),
    ));
    assert_eq!(app.backlog.cash_unconfirmed, 1);
    assert!(app.editable());
    assert_eq!(app.error, "");
    assert_eq!(
        app.draft.lines,
        Vec::<facturox_core::domain::OrderLine>::new()
    );
    assert_eq!(app.history.orders.len(), 1);
    assert_eq!(app.inventory.quantity("p"), Some(2));
}

#[test]
fn synchronization_failure_keeps_confirmed_operation_locked() {
    let mut app = App {
        stale: true,
        active: Some(2),
        ..App::default()
    };
    let _ = app.update(Message::Synchronized(
        2,
        Err(StorageError::Unavailable("disk".into())),
    ));
    assert!(app.stale);
    assert!(app.active.is_none());
    assert!(app.pending.is_none());
    assert_eq!(
        app.draft.lines,
        Vec::<facturox_core::domain::OrderLine>::new()
    );
    assert!(app.error.contains("Changes remain locked"));
    let error = app.error.clone();
    for message in [
        Message::Checkout,
        Message::Create,
        Message::Adjust,
        Message::Edit(Field::Name, "changed".into()),
    ] {
        assert_eq!(app.update(message).units(), 0);
    }
    assert_eq!(app.name, "");
    assert_eq!(app.error, error);
}

#[test]
fn recovery_controls_and_manual_messages_are_absent() {
    let view = include_str!("view.rs");
    let messages = include_str!("messages.rs");
    for label in [
        "Refresh",
        "Retry",
        "Local inventory · order",
        "Message::Open",
    ] {
        assert!(!view.contains(label), "unexpected recovery UI: {label}");
    }
    for variant in ["Refresh", "Retry"] {
        assert!(
            !messages.contains(variant),
            "unexpected manual message: {variant}"
        );
    }
}

#[test]
fn decimal_pesos_are_exact_and_checked() {
    assert_eq!(pesos("1250.50"), Ok(125_050));
    assert_eq!(pesos("12,5"), Ok(1250));
    assert_eq!(pesos("0"), Ok(0));
    for invalid in ["-1", "1.234", "1e3", "9223372036854775807", ""] {
        assert!(pesos(invalid).is_err());
    }
}
#[test]
fn draft_arithmetic_checks_total_overflow() {
    let product = Product {
        id: "p".into(),
        name: "Product".into(),
        barcode: None,
        price: i64::MAX,
    };
    let mut draft = Draft::default();
    assert!(draft.add(&product).is_ok());
    // The frontend checks the candidate total before publishing the edit.
    let mut candidate = draft.clone();
    let added = candidate.add(&product);
    assert!(added.is_err() || total(&candidate).is_err());
    assert_eq!(total(&draft), Ok(i64::MAX));
}
#[test]
fn uncertain_result_freezes_exact_request_and_local_edits_do_not_schedule_work() {
    let mut app = pending();
    let request = app.pending.clone();
    let task = app.update(Message::Completed(
        1,
        "operation".into(),
        Err(ExecuteError::CommitUnknown("disk".into())),
    ));
    assert_eq!(task.units(), 0);
    let task = app.update(Message::Edit(Field::Name, "changed".into()));
    assert_eq!(task.units(), 0);
    assert_eq!(app.name, "");
    assert_eq!(app.pending, request);
    assert!(app.error.contains("Inspect recorded history"));
    assert!(!app.editable());
    for message in [
        Message::Checkout,
        Message::Create,
        Message::Adjust,
        Message::Discard,
    ] {
        assert_eq!(app.update(message).units(), 0);
        assert_eq!(app.pending, request);
    }
}
#[test]
fn successful_stale_receipt_without_backend_clears_draft_and_stays_locked() {
    let mut app = pending();
    app.draft.lines.push(facturox_core::domain::OrderLine {
        product_id: "p".into(),
        name: "Product".into(),
        unit_price: 100,
        quantity: 1,
    });
    let receipt = Receipt {
        sequence: 9,
        events: vec![],
    };
    let _ = app.update(Message::Completed(
        1,
        "operation".into(),
        Ok(receipt.clone()),
    ));
    assert_eq!(
        app.draft.lines,
        Vec::<facturox_core::domain::OrderLine>::new()
    );
    assert!(app.pending.is_none());
    assert!(app.stale);
    assert!(!app.editable());
    assert_ne!(app.error, "");
    let error = app.error.clone();
    let _ = app.update(Message::Completed(1, "operation".into(), Ok(receipt)));
    assert_eq!(app.error, error);
}
#[test]
fn business_rejection_preserves_draft_and_company_save_errors_preserve_form() {
    let mut app = pending();
    app.draft.lines.push(facturox_core::domain::OrderLine {
        product_id: "p".into(),
        name: "Tea".into(),
        unit_price: 100,
        quantity: 2,
    });
    let lines = app.draft.lines.clone();
    let _ = app.update(Message::Completed(
        1,
        "operation".into(),
        Err(ExecuteError::Rejected(Rejection::Command(
            CommandError::InsufficientQuantity,
        ))),
    ));
    assert_eq!(app.draft.lines, lines);
    assert!(!app.stale);
    assert!(app.pending.is_none());
    app.company.business_name = "Unsaved business".into();
    app.active = Some(2);
    let _ = app.update(Message::CompanySaved(
        2,
        Err(SettingsError::InvalidField {
            field: "Contact",
            max_chars: 200,
        }),
    ));
    assert_eq!(app.company.business_name, "Unsaved business");
}

#[test]
fn local_edits_and_unit_changes_schedule_no_tasks() {
    let mut app = App::default();
    assert_eq!(
        app.update(Message::Edit(Field::Price, "12.50".into()))
            .units(),
        0
    );
    assert_eq!(app.price, "12.50");
    let product = Product {
        id: "p".into(),
        name: "Product".into(),
        barcode: None,
        price: 100,
    };
    stock(&mut app, product);
    assert_eq!(app.update(Message::Add("p".into())).units(), 0);
    assert_eq!(app.update(Message::Add("p".into())).units(), 0);
    assert_eq!(total(&app.draft), Ok(200));
    assert_eq!(app.update(Message::Minus("p".into())).units(), 0);
    assert_eq!(total(&app.draft), Ok(100));
    let _ = app.update(Message::Minus("p".into()));
    assert_eq!(app.draft.lines.len(), 0);
    let _ = app.update(Message::Add("p".into()));
    if let Some(line) = app.draft.lines.first_mut() {
        line.quantity = i64::MAX;
        line.unit_price = 0;
    }
    let _ = app.update(Message::Add("p".into()));
    assert_eq!(
        app.draft.lines.first().map(|line| line.quantity),
        Some(i64::MAX)
    );
    assert_ne!(app.error, "");
}

#[tokio::test]
async fn failed_retry_cannot_settle_an_unknown_commit() {
    use crate::update::execute_with_recovery;
    let mut results = vec![
        Err(ExecuteError::NotCommitted(StorageError::Unavailable(
            "locked".into(),
        ))),
        Err(ExecuteError::CommitUnknown("io".into())),
    ];
    let result = execute_with_recovery(pending().pending.unwrap(), |_| {
        std::future::ready(results.pop().unwrap())
    })
    .await;
    assert!(matches!(result, Err(ExecuteError::CommitUnknown(_))));
    assert_eq!(results.len(), 0);
}

#[test]
fn only_definitely_unsaved_results_unlock_editing() {
    let unavailable = StorageError::Unavailable("locked".into());
    for (error, unlocks) in [
        (ExecuteError::NotCommitted(unavailable.clone()), true),
        (
            ExecuteError::Rejected(Rejection::Command(CommandError::StalePrice)),
            true,
        ),
        (ExecuteError::CommitUnknown("io".into()), false),
        (ExecuteError::OperationConflict, false),
        (ExecuteError::RecordedUnreadable(unavailable), false),
    ] {
        let mut app = pending();
        app.draft.lines.push(facturox_core::domain::OrderLine {
            product_id: "p".into(),
            name: "Tea".into(),
            unit_price: 100,
            quantity: 1,
        });
        let _ = app.update(Message::Completed(1, "operation".into(), Err(error)));
        assert_eq!(app.pending.is_none(), unlocks);
        assert_eq!(app.draft.lines.len(), 1);
        assert_ne!(app.error, "");
    }
}

#[tokio::test]
async fn older_orders_load_while_locked_without_hiding_the_warning() {
    use facturox_core::{
        backend::{Backend, OrderPage, RecordedOrder},
        domain::Order,
    };
    let directory = tempfile::tempdir().unwrap();
    let recorded = |sequence| RecordedOrder {
        sequence,
        order: Order {
            id: sequence.to_string(),
            lines: vec![],
            payment_method: PaymentMethod::Cash,
            created_at: 0,
        },
        status: FiscalStatus::Pending { reason: None },
        returns: Vec::new(),
    };
    let mut app = pending();
    app.backend = Some(
        Backend::open(directory.path().join("test.sqlite"))
            .await
            .unwrap(),
    );
    app.history = OrderPage {
        orders: vec![recorded(9)],
        older_before: Some(9),
    };
    let _ = app.update(Message::Completed(
        1,
        "operation".into(),
        Err(ExecuteError::CommitUnknown("io".into())),
    ));
    let warning = app.error.clone();
    assert_eq!(app.update(Message::LoadOlder).units(), 1);
    let token = app.active.unwrap();
    let _ = app.update(Message::OlderLoaded(
        token,
        Err(StorageError::Unavailable("disk".into())),
    ));
    assert_ne!(app.history_error, "");
    assert_eq!(app.history.older_before, Some(9));
    let _ = app.update(Message::LoadOlder);
    let token = app.active.unwrap();
    let page = OrderPage {
        orders: vec![recorded(4)],
        older_before: None,
    };
    let _ = app.update(Message::OlderLoaded(token, Ok(page.clone())));
    let _ = app.update(Message::OlderLoaded(token, Ok(page)));
    let sequences: Vec<_> = app.history.orders.iter().map(|o| o.sequence).collect();
    assert_eq!(sequences, [9, 4]);
    assert_eq!(app.history_error, "");
    assert_eq!(app.error, warning);
    assert!(app.pending.is_some());
    assert!(!app.editable());
    assert_eq!(app.update(Message::LoadOlder).units(), 0);
}

fn tea() -> Product {
    Product {
        id: "p".into(),
        name: "Tea".into(),
        barcode: None,
        price: 100,
    }
}

#[test]
fn payment_choice_is_local_and_never_carries_to_another_order() {
    use crate::state::Screen;
    let mut app = App::default();
    stock(&mut app, tea());
    // Nothing to pay for yet.
    let _ = app.update(Message::SelectPayment(PaymentMethod::Cash));
    assert_eq!(app.draft.payment_method, None);
    let _ = app.update(Message::Add("p".into()));
    assert_eq!(app.draft.payment_method, None);
    for method in crate::PAYMENT_METHODS {
        assert_eq!(app.update(Message::SelectPayment(method)).units(), 0);
        assert_eq!(app.draft.payment_method, Some(method));
        assert!(app.pending.is_none() && app.active.is_none());
    }
    // A shortcut must not change a choice the cashier cannot see.
    app.screen = Screen::Settings;
    let _ = app.update(Message::SelectPayment(PaymentMethod::Cash));
    assert_eq!(app.draft.payment_method, Some(PaymentMethod::Mp));
    app.screen = Screen::Catalog;
    for clear in [Message::Minus("p".into()), Message::Discard] {
        let _ = app.update(Message::Add("p".into()));
        let _ = app.update(Message::SelectPayment(PaymentMethod::Card));
        app.draft.lines.truncate(1);
        if let Some(line) = app.draft.lines.first_mut() {
            line.quantity = 1;
        }
        let _ = app.update(clear);
        assert_eq!(app.draft.lines.len(), 0);
        assert_eq!(app.draft.payment_method, None);
    }
}

#[tokio::test]
async fn checkout_requires_a_method_and_freezes_the_submitted_one() {
    use facturox_core::backend::Backend;
    let directory = tempfile::tempdir().unwrap();
    let backend = Backend::open(directory.path().join("test.sqlite"))
        .await
        .unwrap();
    let create = Request {
        operation_id: "product".into(),
        command: Command::CreateProduct {
            product: tea(),
            opening_quantity: 5,
        },
    };
    backend.execute(create).await.unwrap();
    let mut app = App {
        inventory: backend.snapshot().await.unwrap(),
        backend: Some(backend.clone()),
        ..App::default()
    };
    let _ = app.update(Message::Add("p".into()));
    assert_eq!(app.update(Message::Checkout).units(), 0);
    assert!(app.pending.is_none());

    let _ = app.update(Message::SelectPayment(PaymentMethod::Mp));
    assert_eq!(app.update(Message::Checkout).units(), 1);
    let request = app.pending.clone().unwrap();
    assert!(matches!(
        &request.command,
        Command::CommitOrder {
            payment_method: PaymentMethod::Mp,
            ..
        }
    ));
    // Neither a second click nor a new choice changes the submitted request.
    assert_eq!(app.update(Message::Checkout).units(), 0);
    let _ = app.update(Message::SelectPayment(PaymentMethod::Cash));
    assert_eq!(app.pending, Some(request.clone()));
    assert_eq!(app.draft.payment_method, Some(PaymentMethod::Mp));

    // A definite rejection keeps the lines and method for another attempt.
    let id = request.operation_id;
    let token = app.active.unwrap();
    let rejected = Err(ExecuteError::Rejected(Rejection::Command(
        CommandError::StalePrice,
    )));
    let _ = app.update(Message::Completed(token, id, rejected));
    assert_eq!(app.draft.lines.len(), 1);
    assert_eq!(app.draft.payment_method, Some(PaymentMethod::Mp));

    // An unknown outcome locks both, and success then clears them.
    let _ = app.update(Message::Checkout);
    let request = app.pending.clone().unwrap();
    let token = app.active.unwrap();
    let unknown = Err(ExecuteError::CommitUnknown("io".into()));
    let _ = app.update(Message::Completed(
        token,
        request.operation_id.clone(),
        unknown,
    ));
    let _ = app.update(Message::SelectPayment(PaymentMethod::Cash));
    assert_eq!(app.pending, Some(request.clone()));
    assert_eq!(app.draft.payment_method, Some(PaymentMethod::Mp));
    let receipt = backend.execute(request.clone()).await.unwrap();
    app.active = Some(token);
    let _ = app.update(Message::Completed(token, request.operation_id, Ok(receipt)));
    assert_eq!(app.draft.lines.len(), 0);
    assert_eq!(app.draft.payment_method, None);
    let recorded = &app.history.orders.first().unwrap().order;
    assert_eq!(recorded.payment_method, PaymentMethod::Mp);
    // A saved sale starts an invoicing pass, which must not lock checkout.
    assert!(!app.invoicing_idle());
    assert!(app.editable());
}

#[test]
fn payment_shortcuts_ignore_modified_keys() {
    use crate::{PAYMENT_METHODS, payment_key, shortcut};
    use iced::keyboard::{Key, Modifiers, key::Named};
    for method in PAYMENT_METHODS {
        let key = Key::Named(payment_key(method).0);
        assert!(matches!(
            shortcut(&key, Modifiers::empty()),
            Some(Message::SelectPayment(chosen)) if chosen == method
        ));
        assert!(shortcut(&key, Modifiers::ALT).is_none());
    }
    assert!(matches!(
        shortcut(&Key::Named(Named::Tab), Modifiers::SHIFT),
        Some(Message::Focus(true))
    ));
    assert!(shortcut(&Key::Named(Named::Enter), Modifiers::empty()).is_none());
}

#[cfg(debug_assertions)]
fn recorded(sequence: i64, payment_method: PaymentMethod) -> facturox_core::backend::RecordedOrder {
    facturox_core::backend::RecordedOrder {
        sequence,
        order: facturox_core::domain::Order {
            id: sequence.to_string(),
            lines: vec![],
            payment_method,
            created_at: 0,
        },
        status: FiscalStatus::Pending { reason: None },
        returns: Vec::new(),
    }
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn invoice_requests_need_confirmation_and_one_pass_runs_at_a_time() {
    use crate::{messages::InvoicePass, state::Invoicing};
    use facturox_core::backend::{Backend, FiscalBacklog};
    let directory = tempfile::tempdir().unwrap();
    let backend = Backend::open(directory.path().join("test.sqlite"))
        .await
        .unwrap();
    let mut app = App {
        backend: Some(backend),
        ..App::default()
    };
    app.history.orders = vec![
        recorded(9, PaymentMethod::Cash),
        recorded(4, PaymentMethod::Cash),
    ];
    // Nothing is sent without confirming that same order.
    assert_eq!(app.update(Message::SendInvoice(9)).units(), 0);
    let _ = app.update(Message::AskInvoice(4));
    assert_eq!(app.update(Message::SendInvoice(9)).units(), 0);
    let _ = app.update(Message::CancelInvoice);
    assert_eq!(app.update(Message::SendInvoice(4)).units(), 0);
    let _ = app.update(Message::AskInvoice(9));
    assert_eq!(app.update(Message::SendInvoice(9)).units(), 1);
    assert_eq!(app.confirming, None);
    assert!(!app.invoicing_idle() && app.editable());

    // Other work waits for this pass. A second click cannot queue a request.
    assert_eq!(app.update(Message::SendInvoice(9)).units(), 0);
    assert_eq!(app.update(Message::CheckInvoices).units(), 0);
    assert_eq!(app.invoicing, Invoicing::RunningThenAgain);
    let rejected = FiscalStatus::Rejected {
        reason: "test".into(),
    };
    let backlog = FiscalBacklog {
        rejected: 1,
        ..FiscalBacklog::default()
    };
    let pass = InvoicePass {
        fake_credit_notes: Ok(std::collections::BTreeSet::new()),
        outcome: Err(StorageError::Unavailable("disk".into())),
        read: Ok((
            vec![(9, rejected.clone()), (7, rejected.clone())],
            backlog.clone(),
        )),
    };
    assert_eq!(app.update(Message::InvoicesChecked(pass)).units(), 1);
    // Saved results are shown even though the pass failed part-way.
    let statuses: Vec<_> = app
        .history
        .orders
        .iter()
        .map(|o| o.status.clone())
        .collect();
    assert_eq!(statuses, [rejected, FiscalStatus::Pending { reason: None }]);
    assert_eq!(app.backlog, backlog);
    assert!(app.invoice_error.contains("Invoicing stopped"));
    assert_eq!(app.invoicing, Invoicing::Running);
    assert_eq!(app.error, "");
}
