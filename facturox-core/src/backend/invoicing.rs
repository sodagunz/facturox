//! Fiscal log storage and invoice processing. The request is committed before
//! the service is called, and no database transaction spans that call.
use super::{
    Backend, EventEnvelope, begin_write, corrupt, load_order, load_returns, now, require_one_row,
};
use crate::{
    domain::{Event, Order, Return},
    error::StorageError,
    fiscal::{
        AuthorizationSource, AuthorizeOutcome, FiscalEvent, FiscalFact, FiscalRequest,
        FiscalService, FiscalStatus, LookupOutcome, sends_automatically,
    },
    stored,
};
use sqlx::{Connection, SqliteConnection};
use std::collections::BTreeMap;

#[cfg(all(test, debug_assertions))]
mod tests;

/// Unresolved orders by what has to happen next. None is an authorized invoice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FiscalBacklog {
    /// The app will send or look these up, including cash requests in progress.
    pub queued: i64,
    /// Cash sales without proof of a register receipt or an invoice.
    pub cash_unconfirmed: i64,
    pub rejected: i64,
    /// Returns whose fiscal correction is unresolved.
    pub corrections: i64,
    /// When the oldest unresolved order was recorded, in Unix epoch milliseconds.
    pub oldest_at: Option<i64>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trigger {
    Automatic,
    Operator,
}
/// One order's row in the rebuildable `fiscal_status` table.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct StatusRow {
    order_sequence: i64,
    latest_sequence: i64,
    stage: String,
}
struct Work {
    order_sequence: i64,
    order: Order,
    latest: i64,
    status: FiscalStatus,
}

fn decode(payload: Option<String>) -> Result<FiscalEvent, StorageError> {
    let payload = payload.ok_or_else(|| corrupt("Fiscal event payload is not valid JSONB"))?;
    stored::decode_fiscal_event(&payload)
}
/// Check the whole fiscal log: one intent per committed order, in commit order
/// and with its recording time, followed only by valid steps. Returns what
/// `fiscal_status` must contain.
pub(super) async fn check_log(
    connection: &mut SqliteConnection,
    events: &[EventEnvelope],
    allow_fake: bool,
) -> Result<Vec<StatusRow>, StorageError> {
    let rows = sqlx::query!(
        "SELECT sequence, CASE WHEN json_valid(payload, 8) THEN json(payload) END AS \"payload?: String\", occurred_at FROM fiscal_events ORDER BY sequence"
    )
    .fetch_all(connection)
    .await?;
    let mut orders = events.iter().filter_map(|envelope| match &envelope.event {
        Event::OrderCommitted(order) => Some((envelope, order)),
        _ => None,
    });
    let mut returns = events.iter().filter_map(|envelope| match &envelope.event {
        Event::ReturnRecorded(returned) => Some(returned),
        _ => None,
    });
    let mut found: BTreeMap<String, (i64, &Order, i64, FiscalStatus)> = BTreeMap::new();
    let mut pending_corrections = BTreeMap::new();
    for (expected, row) in (1_i64..).zip(rows) {
        if row.sequence != expected || row.occurred_at < 0 {
            return Err(corrupt("Invalid fiscal event sequence or time"));
        }
        let (order_id, fact) = match decode(row.payload)? {
            FiscalEvent::Invoice { order_id, fact } => (order_id, fact),
            FiscalEvent::FakeCreditNoteIssued {
                return_id,
                order_id,
                invoice_code,
            } => {
                validate_fake_note(
                    allow_fake,
                    pending_corrections.remove(&return_id).as_deref(),
                    &order_id,
                    &invoice_code,
                    found.get(&order_id).map(|(_, _, _, status)| status),
                )?;
                continue;
            }
            FiscalEvent::CorrectionRecorded {
                return_id,
                order_id,
                value,
            } => {
                let matches = returns.next().is_some_and(|returned| {
                    returned.id == return_id
                        && returned.order_id == order_id
                        && returned.created_at == row.occurred_at
                        && found.get(&order_id).is_some_and(|(_, order, ..)| {
                            order.return_value(&returned.lines) == Some(value)
                        })
                });
                if !matches {
                    return Err(corrupt("A fiscal correction does not match its return"));
                }
                pending_corrections.insert(return_id, order_id);
                continue;
            }
        };
        if let FiscalFact::Authorized { authorization, .. } = &fact
            && authorization.source == AuthorizationSource::Fake
            && !allow_fake
        {
            return Err(StorageError::Incompatible(
                "it contains fake invoice approvals from a debug build".into(),
            ));
        }
        let previous = found.get(&order_id);
        if !fact.follows(previous.map(|(_, _, _, status)| status)) {
            return Err(corrupt("A fiscal event does not follow the previous one"));
        }
        let (order_sequence, order) = if let Some((order_sequence, order, ..)) = previous {
            (*order_sequence, *order)
        } else {
            match orders.next() {
                Some((envelope, order))
                    if order.id == order_id && envelope.occurred_at == row.occurred_at =>
                {
                    (envelope.sequence, order)
                }
                _ => return Err(corrupt("A fiscal intent does not match its order")),
            }
        };
        if matches!(fact, FiscalFact::DispatchStarted { total } if order.total() != Ok(total)) {
            return Err(corrupt("A fiscal request does not match its order's total"));
        }
        let status = fact.status(row.sequence);
        found.insert(order_id, (order_sequence, order, row.sequence, status));
    }
    if orders.next().is_some() {
        return Err(corrupt("A committed order has no fiscal intent"));
    }
    if returns.next().is_some() {
        return Err(corrupt("A return has no fiscal correction"));
    }
    Ok(expected_statuses(found))
}
fn expected_statuses(found: BTreeMap<String, (i64, &Order, i64, FiscalStatus)>) -> Vec<StatusRow> {
    let mut expected: Vec<_> = found
        .into_values()
        .map(
            |(order_sequence, order, latest_sequence, status)| StatusRow {
                order_sequence,
                latest_sequence,
                stage: status.stage(order.payment_method).into(),
            },
        )
        .collect();
    expected.sort_by_key(|row| row.order_sequence);
    expected
}
fn validate_fake_note(
    allow_fake: bool,
    linked_order: Option<&str>,
    order_id: &str,
    invoice_code: &str,
    status: Option<&FiscalStatus>,
) -> Result<(), StorageError> {
    if !allow_fake {
        return Err(StorageError::Incompatible(
            "it contains fake credit notes from a debug build".into(),
        ));
    }
    if linked_order != Some(order_id)
        || !matches!(status, Some(FiscalStatus::Authorized(invoice)) if invoice.source == AuthorizationSource::Fake && invoice.code == invoice_code)
    {
        return Err(corrupt(
            "A fake credit note has no matching return and approved invoice",
        ));
    }
    Ok(())
}
pub(super) async fn status_intact(
    connection: &mut SqliteConnection,
    expected: &[StatusRow],
) -> Result<bool, StorageError> {
    let actual = sqlx::query_as!(
        StatusRow,
        "SELECT order_sequence, latest_sequence, stage FROM fiscal_status ORDER BY order_sequence"
    )
    .fetch_all(connection)
    .await?;
    Ok(actual == expected)
}
/// Write one `fiscal_status` row, for both new orders and rebuilds.
pub(super) async fn insert_status(
    connection: &mut SqliteConnection,
    row: &StatusRow,
) -> Result<(), StorageError> {
    let changed = sqlx::query!(
        "INSERT INTO fiscal_status(order_sequence,latest_sequence,stage) VALUES(?,?,?)",
        row.order_sequence,
        row.latest_sequence,
        row.stage
    )
    .execute(connection)
    .await?
    .rows_affected();
    require_one_row(changed, "fiscal status")
}
async fn append(
    connection: &mut SqliteConnection,
    event: &FiscalEvent,
    occurred_at: i64,
) -> Result<i64, StorageError> {
    let sequence = sqlx::query_scalar!(
        "SELECT COALESCE(MAX(sequence), 0) + 1 AS \"next!: i64\" FROM fiscal_events"
    )
    .fetch_one(&mut *connection)
    .await?;
    let payload = stored::encode_fiscal_event(event)?;
    let changed = sqlx::query!(
        "INSERT INTO fiscal_events(sequence,payload,occurred_at) VALUES(?,jsonb(?),?)",
        sequence,
        payload,
        occurred_at
    )
    .execute(connection)
    .await?
    .rows_affected();
    require_one_row(changed, "fiscal event")?;
    Ok(sequence)
}
/// Record a new order's fiscal obligation. Must share the order's transaction.
pub(super) async fn record_intent(
    connection: &mut SqliteConnection,
    order_sequence: i64,
    order: &Order,
    occurred_at: i64,
) -> Result<(), StorageError> {
    let fact = FiscalFact::IntentRecorded;
    let event = FiscalEvent::Invoice {
        order_id: order.id.clone(),
        fact: fact.clone(),
    };
    let latest_sequence = append(&mut *connection, &event, occurred_at).await?;
    let status = fact.status(latest_sequence);
    let row = StatusRow {
        order_sequence,
        latest_sequence,
        stage: status.stage(order.payment_method).into(),
    };
    insert_status(connection, &row).await
}
/// Record a return's correction obligation. Must share the return's transaction.
pub(super) async fn record_correction(
    connection: &mut SqliteConnection,
    order: &Order,
    returned: &Return,
    order_sequence: i64,
) -> Result<(), StorageError> {
    let value = order
        .return_value(&returned.lines)
        .ok_or_else(|| corrupt("A return does not match its order"))?;
    let event = FiscalEvent::CorrectionRecorded {
        return_id: returned.id.clone(),
        order_id: returned.order_id.clone(),
        value,
    };
    append(connection, &event, returned.created_at).await?;
    if let Some((_, _, FiscalStatus::Authorized(invoice))) =
        statuses(connection, order_sequence, order_sequence)
            .await?
            .pop()
    {
        issue_fake_credit_note(connection, returned, &invoice, returned.created_at).await?;
    }
    Ok(())
}
// This simulator has no external side effect: its approval is the durable log entry.
async fn issue_fake_credit_note(
    connection: &mut SqliteConnection,
    returned: &Return,
    invoice: &crate::fiscal::Authorization,
    occurred_at: i64,
) -> Result<(), StorageError> {
    if cfg!(debug_assertions) && invoice.source == AuthorizationSource::Fake {
        append(
            connection,
            &FiscalEvent::FakeCreditNoteIssued {
                return_id: returned.id.clone(),
                order_id: returned.order_id.clone(),
                invoice_code: invoice.code.clone(),
            },
            occurred_at,
        )
        .await?;
    }
    Ok(())
}
/// Read `(order sequence, latest fiscal sequence, status)`, newest order first.
pub(super) async fn statuses(
    connection: &mut SqliteConnection,
    from: i64,
    to: i64,
) -> Result<Vec<(i64, i64, FiscalStatus)>, StorageError> {
    sqlx::query!(
        "SELECT s.order_sequence, s.latest_sequence, CASE WHEN json_valid(f.payload, 8) THEN json(f.payload) END AS \"payload?: String\" FROM fiscal_status s JOIN fiscal_events f ON f.sequence = s.latest_sequence WHERE s.order_sequence BETWEEN ? AND ? ORDER BY s.order_sequence DESC",
        from,
        to
    )
    .fetch_all(connection)
    .await?
    .into_iter()
    .map(|row| {
        let FiscalEvent::Invoice { fact, .. } = decode(row.payload)? else {
            return Err(corrupt("An order's fiscal status points to a correction"));
        };
        let status = fact.status(row.latest_sequence);
        Ok((row.order_sequence, row.latest_sequence, status))
    })
    .collect()
}
async fn load_work(
    connection: &mut SqliteConnection,
    order_sequence: i64,
) -> Result<Work, StorageError> {
    let order = load_order(&mut *connection, order_sequence).await?;
    let (_, latest, status) = statuses(connection, order_sequence, order_sequence)
        .await?
        .pop()
        .ok_or_else(|| corrupt("An order has no fiscal status"))?;
    Ok(Work {
        order_sequence,
        order,
        latest,
        status,
    })
}

impl Backend {
    /// Count the orders whose fiscal handling is unresolved.
    /// # Errors
    /// Returns storage failures.
    pub async fn fiscal_backlog(&self) -> Result<FiscalBacklog, StorageError> {
        let mut state = self.state.lock().await;
        let mut backlog = sqlx::query_as!(
            FiscalBacklog,
            "SELECT COALESCE(SUM(s.stage='queued'),0) AS \"queued!: i64\", COALESCE(SUM(s.stage='cash_unconfirmed'),0) AS \"cash_unconfirmed!: i64\", COALESCE(SUM(s.stage='rejected'),0) AS \"rejected!: i64\", (SELECT COUNT(*) FROM returns) AS \"corrections!: i64\", MIN(e.occurred_at) AS \"oldest_at?: i64\" FROM fiscal_status s JOIN inventory_events e ON e.sequence = s.order_sequence WHERE s.stage <> 'authorized'"
        )
        .fetch_one(&mut state.connection)
        .await?;
        let issued = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM fiscal_events WHERE json_type(payload, '$.FakeCreditNoteIssued') = 'object'")
            .fetch_one(&mut state.connection).await?;
        backlog.corrections = backlog.corrections.saturating_sub(issued);
        Ok(backlog)
    }
    /// Return IDs with a recorded simulated credit note.
    /// # Errors
    /// Returns storage failures.
    pub async fn fake_credit_notes(
        &self,
    ) -> Result<std::collections::BTreeSet<String>, StorageError> {
        let mut state = self.state.lock().await;
        let ids = sqlx::query_scalar::<_, String>("SELECT json_extract(payload, '$.FakeCreditNoteIssued.return_id') FROM fiscal_events WHERE json_type(payload, '$.FakeCreditNoteIssued') = 'object'")
            .fetch_all(&mut state.connection).await?;
        Ok(ids.into_iter().collect())
    }
    /// Read the status of every order from this position onward.
    /// # Errors
    /// Returns storage failures or unreadable fiscal records.
    pub async fn fiscal_statuses(
        &self,
        from: i64,
    ) -> Result<Vec<(i64, FiscalStatus)>, StorageError> {
        let mut state = self.state.lock().await;
        let rows = statuses(&mut state.connection, from, i64::MAX).await?;
        Ok(rows
            .into_iter()
            .map(|(order_sequence, _, status)| (order_sequence, status))
            .collect())
    }
    /// Take one step for each queued order: send Card and MP orders that are
    /// pending, and look up open attempts for every method. Never starts a cash
    /// request and never resends a rejected one.
    /// # Errors
    /// Stops at the first storage failure. Any open attempt stays recorded.
    pub async fn process_invoices<S: FiscalService>(
        &self,
        service: &S,
    ) -> Result<(), StorageError> {
        let _one_at_a_time = self.invoicing.lock().await;
        let queued = {
            let mut state = self.state.lock().await;
            sqlx::query_scalar!(
                "SELECT order_sequence FROM fiscal_status WHERE stage='queued' ORDER BY order_sequence"
            )
            .fetch_all(&mut state.connection)
            .await?
        };
        for order_sequence in queued {
            self.step(service, order_sequence, Trigger::Automatic)
                .await?;
        }
        Ok(())
    }
    /// Start a request an operator asked for: a cash sale the register did not
    /// issue, or an order whose last request was rejected. An order with an
    /// open attempt is only looked up. An authorized order is left unchanged.
    /// # Errors
    /// Returns storage failures. Any open attempt stays recorded.
    pub async fn send_invoice<S: FiscalService>(
        &self,
        service: &S,
        order_sequence: i64,
    ) -> Result<(), StorageError> {
        let _one_at_a_time = self.invoicing.lock().await;
        self.step(service, order_sequence, Trigger::Operator).await
    }
    async fn step<S: FiscalService>(
        &self,
        service: &S,
        order_sequence: i64,
        trigger: Trigger,
    ) -> Result<(), StorageError> {
        let work = {
            let mut state = self.state.lock().await;
            let mut tx = state.connection.begin().await?;
            load_work(&mut tx, order_sequence).await?
        };
        let total = work.order.total().map_err(corrupt)?;
        let request = |attempt| FiscalRequest {
            order_id: work.order.id.clone(),
            attempt,
            total,
        };
        if let Some(attempt) = work.status.open_attempt() {
            let fact = match service.look_up(&request(attempt)).await {
                LookupOutcome::Found(authorization) => FiscalFact::Authorized {
                    attempt,
                    authorization,
                },
                LookupOutcome::NotFound => FiscalFact::NotSent {
                    attempt,
                    reason: "The last request was not issued".into(),
                },
                LookupOutcome::Mismatch(reason) => FiscalFact::NeedsAttention { attempt, reason },
                // Proves nothing, so the attempt stays open.
                LookupOutcome::Unavailable(reason) => FiscalFact::Uncertain { attempt, reason },
            };
            // Repeated or weaker evidence does not replace what is recorded.
            if fact.follows(Some(&work.status)) {
                self.record(&work, fact).await?;
            }
            return Ok(());
        }
        let may_send = match work.status {
            FiscalStatus::Pending { .. } => {
                trigger == Trigger::Operator || sends_automatically(work.order.payment_method)
            }
            FiscalStatus::Rejected { .. } => trigger == Trigger::Operator,
            _ => false,
        };
        if !may_send {
            return Ok(());
        }
        // If this commit fails or is unclear, return without sending.
        let dispatched = self
            .record(&work, FiscalFact::DispatchStarted { total })
            .await?;
        let attempt = dispatched.latest;
        let fact = match service.authorize(&request(attempt)).await {
            AuthorizeOutcome::Authorized(authorization) => FiscalFact::Authorized {
                attempt,
                authorization,
            },
            AuthorizeOutcome::Rejected(reason) => FiscalFact::Rejected { attempt, reason },
            AuthorizeOutcome::NotSent(reason) => FiscalFact::NotSent { attempt, reason },
            AuthorizeOutcome::Unknown(reason) => FiscalFact::Uncertain { attempt, reason },
        };
        // If saving this fails, the open attempt forces a lookup next time.
        self.record(&dispatched, fact).await?;
        Ok(())
    }
    /// Commit one fact, only if the order has not changed since it was read.
    async fn record(&self, work: &Work, fact: FiscalFact) -> Result<Work, StorageError> {
        let mut state = self.state.lock().await;
        let mut tx = begin_write(&mut state.connection).await?;
        let current = load_work(&mut tx, work.order_sequence).await?;
        if current.latest != work.latest {
            return Err(StorageError::Unavailable(
                "This order's invoice changed at the same time; check it again".into(),
            ));
        }
        if !fact.follows(Some(&current.status)) {
            return Err(corrupt("Invalid fiscal step"));
        }
        let event = FiscalEvent::Invoice {
            order_id: current.order.id.clone(),
            fact: fact.clone(),
        };
        let occurred_at = now(&mut tx).await?;
        let latest = append(&mut tx, &event, occurred_at).await?;
        let status = fact.status(latest);
        let next_stage = status.stage(current.order.payment_method);
        let changed = sqlx::query!(
            "UPDATE fiscal_status SET latest_sequence=?, stage=? WHERE order_sequence=?",
            latest,
            next_stage,
            work.order_sequence
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        require_one_row(changed, "fiscal status")?;
        if let FiscalStatus::Authorized(invoice) = &status {
            for (_, returned) in
                load_returns(&mut tx, work.order_sequence, work.order_sequence).await?
            {
                issue_fake_credit_note(&mut tx, &returned, invoice, occurred_at).await?;
            }
        }
        tx.commit().await?;
        Ok(Work {
            latest,
            status,
            ..current
        })
    }
}
