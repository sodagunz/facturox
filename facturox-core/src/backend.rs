//! Public UI-neutral application interface; SQLite stays private.
#![allow(
    clippy::significant_drop_tightening,
    reason = "The transaction borrows the locked connection until commit or rollback; keep the guard scoped to the operation."
)]
mod invoicing;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;
use crate::{
    domain::{Command, Event, EventEnvelope, Inventory, Order, Return, ReturnBalance},
    error::{ExecuteError, Rejection, SettingsError, StorageError},
    fiscal::FiscalStatus,
    stored,
};
pub use invoicing::FiscalBacklog;
use sqlx::{Connection, SqliteConnection};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Mutex;

/// Orders returned by one [`Backend::order_history`] call.
const ORDER_PAGE_SIZE: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub operation_id: String,
    pub command: Command,
}
/// The events recorded for one operation, read back unchanged on exact retry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// Position of the last event in this batch.
    pub sequence: i64,
    pub events: Vec<EventEnvelope>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedOrder {
    pub sequence: i64,
    pub order: Order,
    pub status: FiscalStatus,
    /// Returns recorded against this order, oldest first.
    pub returns: Vec<Return>,
}
impl RecordedOrder {
    /// Units of a product that can still be returned from this order.
    #[must_use]
    pub fn returnable(&self, product_id: &str) -> i64 {
        let mut balance = ReturnBalance::new(&self.order);
        for returned in &self.returns {
            if balance.record(returned).is_err() {
                return 0;
            }
        }
        balance.remaining(product_id).unwrap_or(0)
    }
}
/// Recorded orders, most recently committed first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderPage {
    pub orders: Vec<RecordedOrder>,
    /// Pass to [`Backend::order_history`] for older orders; `None` at the end.
    pub older_before: Option<i64>,
}
/// Debug builds use their own database, so development cannot touch shop data.
const fn data_folder(debug_build: bool) -> &'static str {
    if debug_build {
        "facturox-dev"
    } else {
        "facturox"
    }
}
pub(crate) fn data_directory() -> Result<PathBuf, StorageError> {
    directories::ProjectDirs::from("", "", data_folder(cfg!(debug_assertions)))
        .map(|dirs| dirs.data_dir().to_owned())
        .ok_or_else(|| StorageError::Unavailable("No platform data directory".into()))
}
/// Operator-entered details, not fiscal verification or Inventory events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompanyDetails {
    pub business_name: String,
    pub tax_identifier: String,
    pub address: String,
    pub contact: String,
}
fn validate_field(
    value: &str,
    field: &'static str,
    max_chars: usize,
) -> Result<String, SettingsError> {
    let value = value.trim();
    if value.chars().count() > max_chars || value.chars().any(char::is_control) {
        return Err(SettingsError::InvalidField { field, max_chars });
    }
    Ok(value.to_owned())
}
/// Concrete local adapter: no generic repository or UI-specific service trait.
/// Clones share one connection and committed aggregate behind the same mutex.
#[derive(Clone)]
pub struct Backend {
    state: Arc<Mutex<BackendState>>,
    /// Held for a whole invoice pass, so clones cannot look up an attempt that
    /// another is still sending. It does not cover other processes.
    invoicing: Arc<Mutex<()>>,
    rebuilt_on_open: bool,
}
struct BackendState {
    connection: SqliteConnection,
    inventory: Inventory,
    #[cfg(test)]
    reloads: usize,
}
fn corrupt(error: impl std::fmt::Display) -> StorageError {
    StorageError::Corrupt(error.to_string())
}
/// Require a write to touch exactly the row it targets.
fn require_one_row(changed: u64, target: &str) -> Result<(), StorageError> {
    if changed == 1 {
        Ok(())
    } else {
        Err(corrupt(format!("Expected to write one {target} row")))
    }
}
/// Result of the work done under the write lock, before any COMMIT.
enum Prepared {
    /// Answered from existing records; there is nothing to commit.
    Settled(Result<Receipt, ExecuteError>),
    Staged {
        inventory: Inventory,
        receipt: Receipt,
        reloaded: bool,
    },
}
struct EventRow {
    sequence: i64,
    /// Absent when the stored bytes are not valid JSONB.
    payload: Option<String>,
    occurred_at: i64,
    operation_id: String,
}
impl EventRow {
    fn decode(self) -> Result<EventEnvelope, StorageError> {
        let payload = self
            .payload
            .ok_or_else(|| corrupt("Event payload is not valid JSONB"))?;
        let event = stored::decode_event(&payload)?;
        if self.occurred_at < 0
            || self.operation_id.trim().is_empty()
            || matches!(
                &event,
                Event::OrderCommitted(Order { created_at, .. })
                | Event::ReturnRecorded(Return { created_at, .. })
                    if *created_at != self.occurred_at
            )
        {
            return Err(corrupt("Invalid event recording metadata"));
        }
        Ok(EventEnvelope {
            sequence: self.sequence,
            operation_id: self.operation_id,
            occurred_at: self.occurred_at,
            event,
        })
    }
}
#[derive(PartialEq, Eq)]
struct OrderIndexRow {
    sequence: i64,
    id: String,
}
#[derive(PartialEq, Eq)]
struct ReturnIndexRow {
    sequence: i64,
    id: String,
    order_sequence: i64,
}
/// State derived from the fully checked event log.
struct Log {
    inventory: Inventory,
    /// What the `orders` index must contain.
    orders: Vec<OrderIndexRow>,
    /// What the `returns` index must contain.
    returns: Vec<ReturnIndexRow>,
    /// What `fiscal_status` must contain.
    fiscal: Vec<invoicing::StatusRow>,
}
// A head comparison is valid for the append-only event log. In-place edits are
// unsupported; reopen or explicitly rebuild to audit the full event log.
async fn event_head(connection: &mut SqliteConnection) -> Result<i64, StorageError> {
    Ok(sqlx::query_scalar!(
        "SELECT COALESCE(MAX(sequence), 0) AS \"head!: i64\" FROM inventory_events"
    )
    .fetch_one(connection)
    .await?)
}
/// Check that the commands' event ranges cover the whole log exactly once. This
/// detects a removed tail, unless its commands were removed as well.
async fn check_commands(
    connection: &mut SqliteConnection,
    events: &[EventEnvelope],
) -> Result<(), StorageError> {
    let commands = sqlx::query!(
        "SELECT id, first_sequence, last_sequence FROM inventory_commands ORDER BY first_sequence"
    )
    .fetch_all(connection)
    .await?;
    let mut events = events.iter().peekable();
    for command in commands {
        for expected in command.first_sequence..=command.last_sequence {
            if !events
                .next()
                .is_some_and(|e| e.sequence == expected && e.operation_id == command.id)
            {
                return Err(corrupt("A recorded command does not match its events"));
            }
        }
    }
    if events.peek().is_some() {
        return Err(corrupt("Recorded events have no matching command"));
    }
    Ok(())
}
/// Check every return against its order and the returns before it.
fn check_returns(events: &[EventEnvelope]) -> Result<Vec<ReturnIndexRow>, StorageError> {
    let mut orders = BTreeMap::new();
    let mut returns = Vec::new();
    for envelope in events {
        match &envelope.event {
            Event::OrderCommitted(order) => {
                orders.insert(&order.id, (envelope.sequence, ReturnBalance::new(order)));
            }
            Event::ReturnRecorded(returned) => {
                let (order_sequence, balance) = orders
                    .get_mut(&returned.order_id)
                    .ok_or_else(|| corrupt("A return has no earlier order"))?;
                balance.record(returned).map_err(corrupt)?;
                returns.push(ReturnIndexRow {
                    sequence: envelope.sequence,
                    id: returned.id.clone(),
                    order_sequence: *order_sequence,
                });
            }
            Event::ProductCreated(_) | Event::ProductQuantityAdjusted { .. } => {}
        }
    }
    Ok(returns)
}
async fn load_log(connection: &mut SqliteConnection) -> Result<Log, StorageError> {
    let events = sqlx::query_as!(
        EventRow,
        "SELECT sequence, CASE WHEN json_valid(payload, 8) THEN json(payload) END AS \"payload?: String\", occurred_at, operation_id FROM inventory_events ORDER BY sequence"
    )
    .fetch_all(&mut *connection)
    .await?
    .into_iter()
    .map(EventRow::decode)
    .collect::<Result<Vec<_>, _>>()?;
    check_commands(&mut *connection, &events).await?;
    let returns = check_returns(&events)?;
    let fiscal = invoicing::check_log(connection, &events, cfg!(debug_assertions)).await?;
    let mut inventory = Inventory::default();
    let mut orders = Vec::new();
    for envelope in events {
        inventory.apply(&envelope.event).map_err(corrupt)?;
        if inventory.sequence() != envelope.sequence {
            return Err(corrupt("Noncontiguous event sequence"));
        }
        if let Event::OrderCommitted(order) = envelope.event {
            orders.push(OrderIndexRow {
                sequence: envelope.sequence,
                id: order.id,
            });
        }
    }
    Ok(Log {
        inventory,
        orders,
        returns,
        fiscal,
    })
}
async fn projections_intact(
    connection: &mut SqliteConnection,
    expected: &Log,
) -> Result<bool, StorageError> {
    let actual = sqlx::query_as!(
        OrderIndexRow,
        "SELECT sequence, id FROM orders ORDER BY sequence"
    )
    .fetch_all(&mut *connection)
    .await?;
    let returns = sqlx::query_as!(
        ReturnIndexRow,
        "SELECT sequence, id, order_sequence FROM returns ORDER BY sequence"
    )
    .fetch_all(&mut *connection)
    .await?;
    Ok(actual == expected.orders
        && returns == expected.returns
        && invoicing::status_intact(connection, &expected.fiscal).await?)
}
/// Reload state after another writer. Never repairs: that only happens on open
/// or through an explicit rebuild.
async fn replay(connection: &mut SqliteConnection) -> Result<Inventory, StorageError> {
    let log = load_log(&mut *connection).await?;
    if !projections_intact(connection, &log).await? {
        return Err(corrupt(
            "The order or pending invoice list does not match recorded events; restart the app to rebuild it",
        ));
    }
    Ok(log.inventory)
}
/// Write one `orders` row, for both new commands and rebuilds.
async fn index_order(
    connection: &mut SqliteConnection,
    sequence: i64,
    id: &str,
) -> Result<(), StorageError> {
    let changed = sqlx::query!("INSERT INTO orders(sequence,id) VALUES(?,?)", sequence, id)
        .execute(connection)
        .await?
        .rows_affected();
    require_one_row(changed, "order index")
}
/// Write one `returns` row, for both new commands and rebuilds.
async fn index_return(
    connection: &mut SqliteConnection,
    row: &ReturnIndexRow,
) -> Result<(), StorageError> {
    let changed = sqlx::query!(
        "INSERT INTO returns(sequence,id,order_sequence) VALUES(?,?,?)",
        row.sequence,
        row.id,
        row.order_sequence
    )
    .execute(connection)
    .await?
    .rows_affected();
    require_one_row(changed, "return index")
}
async fn load_order(
    connection: &mut SqliteConnection,
    sequence: i64,
) -> Result<Order, StorageError> {
    let row = sqlx::query_as!(
        EventRow,
        "SELECT sequence, CASE WHEN json_valid(payload, 8) THEN json(payload) END AS \"payload?: String\", occurred_at, operation_id FROM inventory_events WHERE sequence=?",
        sequence
    )
    .fetch_one(connection)
    .await?;
    match row.decode()?.event {
        Event::OrderCommitted(order) => Ok(order),
        _ => Err(corrupt("An order reference points to another event type")),
    }
}
/// Read `(order sequence, return)` for a range of orders, oldest return first.
async fn load_returns(
    connection: &mut SqliteConnection,
    from: i64,
    to: i64,
) -> Result<Vec<(i64, Return)>, StorageError> {
    let rows = sqlx::query!(
        "SELECT r.order_sequence, e.sequence AS \"sequence!\", CASE WHEN json_valid(e.payload, 8) THEN json(e.payload) END AS \"payload?: String\", e.occurred_at, e.operation_id FROM returns r JOIN inventory_events e ON e.sequence = r.sequence WHERE r.order_sequence BETWEEN ? AND ? ORDER BY r.sequence",
        from,
        to
    )
    .fetch_all(connection)
    .await?;
    rows.into_iter()
        .map(|row| {
            let event = EventRow {
                sequence: row.sequence,
                payload: row.payload,
                occurred_at: row.occurred_at,
                operation_id: row.operation_id,
            };
            match event.decode()?.event {
                Event::ReturnRecorded(returned) => Ok((row.order_sequence, returned)),
                _ => Err(corrupt("The return index points to another event type")),
            }
        })
        .collect()
}
async fn find_order(
    connection: &mut SqliteConnection,
    id: &str,
) -> Result<Option<i64>, StorageError> {
    Ok(
        sqlx::query_scalar!("SELECT sequence FROM orders WHERE id=?", id)
            .fetch_optional(connection)
            .await?,
    )
}
/// Check the limits that need recorded history. Must run under the write lock.
/// Returns why the command is rejected, if it is.
async fn check_history(
    connection: &mut SqliteConnection,
    command: &Command,
) -> Result<Option<Rejection>, StorageError> {
    match command {
        Command::CommitOrder { id, .. } => Ok(find_order(connection, id)
            .await?
            .map(|_| Rejection::DuplicateOrder)),
        Command::RecordReturn {
            id,
            order_id,
            lines,
            ..
        } => {
            if sqlx::query_scalar!(
                "SELECT EXISTS(SELECT 1 FROM returns WHERE id=?) AS \"found!: bool\"",
                id
            )
            .fetch_one(&mut *connection)
            .await?
            {
                return Ok(Some(Rejection::DuplicateReturn));
            }
            let Some(sequence) = find_order(&mut *connection, order_id).await? else {
                return Ok(Some(Rejection::UnknownOrder));
            };
            let order = load_order(&mut *connection, sequence).await?;
            let mut balance = ReturnBalance::new(&order);
            for (_, earlier) in load_returns(connection, sequence, sequence).await? {
                balance.record(&earlier).map_err(corrupt)?;
            }
            Ok(balance.check(lines).err().map(Rejection::Command))
        }
        Command::CreateProduct { .. } | Command::AdjustProductQuantity { .. } => Ok(None),
    }
}
/// Current time from SQLite, in Unix epoch milliseconds.
async fn now(connection: &mut SqliteConnection) -> Result<i64, StorageError> {
    Ok(sqlx::query_scalar!(
        "SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS \"occurred_at!: i64\""
    )
    .fetch_one(connection)
    .await?)
}
async fn begin_write(
    connection: &mut SqliteConnection,
) -> Result<sqlx::Transaction<'_, sqlx::Sqlite>, StorageError> {
    Ok(connection.begin_with("BEGIN IMMEDIATE").await?)
}
/// Rebuild the read models, but only from a log that passes every check.
async fn rebuild(connection: &mut SqliteConnection) -> Result<Inventory, StorageError> {
    let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
    let log = load_log(&mut tx).await?;
    sqlx::query!("DELETE FROM fiscal_status")
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM returns")
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM orders").execute(&mut *tx).await?;
    for order in &log.orders {
        index_order(&mut tx, order.sequence, &order.id).await?;
    }
    for row in &log.returns {
        index_return(&mut tx, row).await?;
    }
    for row in &log.fiscal {
        invoicing::insert_status(&mut tx, row).await?;
    }
    tx.commit().await?;
    Ok(log.inventory)
}
/// Read back the events recorded for an operation.
async fn read_receipt(
    connection: &mut SqliteConnection,
    operation_id: &str,
    first: i64,
    last: i64,
) -> Result<Receipt, StorageError> {
    let events = sqlx::query_as!(
        EventRow,
        "SELECT sequence, CASE WHEN json_valid(payload, 8) THEN json(payload) END AS \"payload?: String\", occurred_at, operation_id FROM inventory_events WHERE sequence BETWEEN ? AND ? ORDER BY sequence",
        first,
        last
    )
    .fetch_all(connection)
    .await?
    .into_iter()
    .map(EventRow::decode)
    .collect::<Result<Vec<_>, _>>()?;
    let complete = events.last().is_some_and(|event| event.sequence == last)
        && (first..=last)
            .zip(&events)
            .all(|(sequence, e)| e.sequence == sequence && e.operation_id == operation_id);
    if !complete {
        return Err(corrupt("A recorded command does not match its events"));
    }
    Ok(Receipt {
        sequence: last,
        events,
    })
}
/// Write one decided batch: its events, order index rows and retry identity.
async fn append(
    connection: &mut SqliteConnection,
    inventory: &mut Inventory,
    request: &Request,
    decided: Vec<Event>,
    occurred_at: i64,
) -> Result<Receipt, StorageError> {
    let mut events = Vec::with_capacity(decided.len());
    for event in decided {
        inventory.apply(&event).map_err(corrupt)?;
        let sequence = inventory.sequence();
        let payload = stored::encode_event(&event)?;
        let changed = sqlx::query!(
            "INSERT INTO inventory_events(sequence,payload,occurred_at,operation_id) VALUES(?,jsonb(?),?,?)",
            sequence,
            payload,
            occurred_at,
            request.operation_id
        )
        .execute(&mut *connection)
        .await?
        .rows_affected();
        require_one_row(changed, "event")?;
        match &event {
            Event::OrderCommitted(order) => {
                index_order(&mut *connection, sequence, &order.id).await?;
                invoicing::record_intent(&mut *connection, sequence, order, occurred_at).await?;
            }
            Event::ReturnRecorded(returned) => {
                let order_sequence = find_order(&mut *connection, &returned.order_id)
                    .await?
                    .ok_or_else(|| corrupt("A return has no earlier order"))?;
                let order = load_order(&mut *connection, order_sequence).await?;
                let row = ReturnIndexRow {
                    sequence,
                    id: returned.id.clone(),
                    order_sequence,
                };
                index_return(&mut *connection, &row).await?;
                invoicing::record_correction(&mut *connection, &order, returned, order_sequence)
                    .await?;
            }
            Event::ProductCreated(_) | Event::ProductQuantityAdjusted { .. } => {}
        }
        events.push(EventEnvelope {
            sequence,
            operation_id: request.operation_id.clone(),
            occurred_at,
            event,
        });
    }
    let first = events
        .first()
        .map(|event| event.sequence)
        .ok_or_else(|| corrupt("A command produced no events"))?;
    let receipt = Receipt {
        sequence: inventory.sequence(),
        events,
    };
    let command = stored::encode_command(&request.command)?;
    let changed = sqlx::query!(
        "INSERT INTO inventory_commands(id,command,first_sequence,last_sequence) VALUES(?,?,?,?)",
        request.operation_id,
        command,
        first,
        receipt.sequence
    )
    .execute(&mut *connection)
    .await?
    .rows_affected();
    require_one_row(changed, "command")?;
    Ok(receipt)
}
async fn prepare(
    connection: &mut SqliteConnection,
    cached: &Inventory,
    request: &Request,
) -> Result<Prepared, StorageError> {
    if let Some(previous) = sqlx::query!(
        "SELECT command, first_sequence, last_sequence FROM inventory_commands WHERE id=?",
        request.operation_id
    )
    .fetch_optional(&mut *connection)
    .await?
    {
        // From here the operation is known to be recorded: no failure may
        // suggest otherwise. Compare values, not JSON text.
        let result = match stored::decode_command(&previous.command) {
            Ok(command) if command == request.command => read_receipt(
                connection,
                &request.operation_id,
                previous.first_sequence,
                previous.last_sequence,
            )
            .await
            .map_err(ExecuteError::RecordedUnreadable),
            Ok(_) => Err(ExecuteError::OperationConflict),
            Err(error) => Err(ExecuteError::RecordedUnreadable(error)),
        };
        return Ok(Prepared::Settled(result));
    }
    let reloaded = event_head(&mut *connection).await? != cached.sequence();
    let mut inventory = if reloaded {
        replay(&mut *connection).await?
    } else {
        cached.clone()
    };
    if let Some(rejection) = check_history(&mut *connection, &request.command).await? {
        return Ok(Prepared::Settled(Err(ExecuteError::Rejected(rejection))));
    }
    let occurred_at = now(&mut *connection).await?;
    let decided = match inventory.decide(&request.command, occurred_at) {
        Ok(events) => events,
        Err(error) => {
            return Ok(Prepared::Settled(Err(ExecuteError::Rejected(
                Rejection::Command(error),
            ))));
        }
    };
    let receipt = append(connection, &mut inventory, request, decided, occurred_at).await?;
    Ok(Prepared::Staged {
        inventory,
        receipt,
        reloaded,
    })
}
impl Backend {
    /// Open once at composition time using the platform data directory.
    /// # Errors
    /// Returns an error if the directory, database or event log cannot be opened.
    pub async fn open_default() -> Result<Self, StorageError> {
        Self::open(data_directory()?.join("db.sqlite")).await
    }
    /// Open an explicit database, useful for isolated tests and maintenance.
    /// Checks all recorded history. If only the read models are wrong, rebuilds
    /// them and reports that through [`Self::rebuilt_on_open`].
    /// # Errors
    /// Returns an error for migration, event log or filesystem failures.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let mut connection = crate::database::open(path.as_ref()).await?;
        let mut tx = connection.begin().await?;
        let log = load_log(&mut tx).await?;
        let intact = projections_intact(&mut tx, &log).await?;
        tx.commit().await?;
        let inventory = if intact {
            log.inventory
        } else {
            rebuild(&mut connection).await?
        };
        Ok(Self {
            state: Arc::new(Mutex::new(BackendState {
                connection,
                inventory,
                #[cfg(test)]
                reloads: 0,
            })),
            invoicing: Arc::default(),
            rebuilt_on_open: !intact,
        })
    }
    /// Whether opening found and rebuilt damaged read models. Tell the operator.
    #[must_use]
    pub const fn rebuilt_on_open(&self) -> bool {
        self.rebuilt_on_open
    }
    /// Return a consistent event-derived snapshot.
    /// # Errors
    /// Fails safely on invalid event entries or unreadable storage.
    pub async fn snapshot(&self) -> Result<Inventory, StorageError> {
        let mut state = self.state.lock().await;
        let BackendState {
            connection,
            inventory,
            ..
        } = &mut *state;
        let mut tx = connection.begin().await?;
        let head = event_head(&mut tx).await?;
        let refreshed = if head == inventory.sequence() {
            None
        } else {
            Some(replay(&mut tx).await?)
        };
        tx.commit().await?;
        if let Some(refreshed) = refreshed {
            state.inventory = refreshed;
            #[cfg(test)]
            {
                state.reloads += 1;
            }
        }
        Ok(state.inventory.clone())
    }
    /// Commit events, projections and exact-retry identity in one write transaction.
    /// # Errors
    /// See [`ExecuteError`]: each variant states what is known to be recorded.
    pub async fn execute(&self, request: Request) -> Result<Receipt, ExecuteError> {
        if request.operation_id.trim().is_empty() {
            return Err(ExecuteError::Rejected(Rejection::MissingOperationId));
        }
        let mut state = self.state.lock().await;
        let BackendState {
            connection,
            inventory: cached,
            ..
        } = &mut *state;
        // Keep these phases separate: only a COMMIT error leaves the outcome unknown.
        let mut tx = connection
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| ExecuteError::NotCommitted(error.into()))?;
        let prepared = prepare(&mut tx, cached, &request)
            .await
            .map_err(ExecuteError::NotCommitted)?;
        match prepared {
            Prepared::Settled(result) => result,
            Prepared::Staged {
                inventory,
                receipt,
                reloaded,
            } => {
                tx.commit()
                    .await
                    .map_err(|error| ExecuteError::CommitUnknown(error.to_string()))?;
                state.inventory = inventory;
                #[cfg(test)]
                if reloaded {
                    state.reloads += 1;
                }
                #[cfg(not(test))]
                let _ = reloaded;
                Ok(receipt)
            }
        }
    }
    /// Read one page of recorded orders, newest first. Pages follow commit
    /// sequence, which clock changes cannot reorder.
    /// # Errors
    /// Fails if storage is unreadable or the index points to another event type.
    pub async fn order_history(&self, before: Option<i64>) -> Result<OrderPage, StorageError> {
        let before = before.unwrap_or(i64::MAX);
        // One extra row shows whether an older page exists.
        let limit = i64::try_from(ORDER_PAGE_SIZE + 1).map_err(corrupt)?;
        let mut state = self.state.lock().await;
        let mut tx = state.connection.begin().await?;
        let rows = sqlx::query_as!(
            EventRow,
            "SELECT e.sequence AS \"sequence!\", CASE WHEN json_valid(e.payload, 8) THEN json(e.payload) END AS \"payload?: String\", e.occurred_at, e.operation_id FROM orders o JOIN inventory_events e ON e.sequence = o.sequence WHERE o.sequence < ? ORDER BY o.sequence DESC LIMIT ?",
            before,
            limit
        )
        .fetch_all(&mut *tx)
        .await?;
        let more = rows.len() > ORDER_PAGE_SIZE;
        let shown = rows.len().min(ORDER_PAGE_SIZE);
        let newest = rows.first().map_or(0, |row| row.sequence);
        let oldest = rows
            .get(shown.saturating_sub(1))
            .map_or(0, |row| row.sequence);
        let mut statuses = invoicing::statuses(&mut tx, oldest, newest)
            .await?
            .into_iter();
        let mut returns: BTreeMap<i64, Vec<Return>> = BTreeMap::new();
        for (order, returned) in load_returns(&mut tx, oldest, newest).await? {
            returns.entry(order).or_default().push(returned);
        }
        let mut orders = Vec::with_capacity(shown);
        for row in rows.into_iter().take(shown) {
            let envelope = row.decode()?;
            let Event::OrderCommitted(order) = envelope.event else {
                return Err(corrupt("The order index points to another event type"));
            };
            let status = statuses
                .next()
                .filter(|(sequence, ..)| *sequence == envelope.sequence)
                .map(|(_, _, status)| status)
                .ok_or_else(|| corrupt("An order has no fiscal status"))?;
            orders.push(RecordedOrder {
                sequence: envelope.sequence,
                order,
                status,
                returns: returns.remove(&envelope.sequence).unwrap_or_default(),
            });
        }
        let older_before = orders.last().filter(|_| more).map(|o| o.sequence);
        Ok(OrderPage {
            orders,
            older_before,
        })
    }
    /// Atomically rebuild the read models from the authoritative event log.
    /// # Errors
    /// Invalid history or index errors roll back the entire rebuild.
    pub async fn rebuild_projections(&self) -> Result<(), StorageError> {
        let mut state = self.state.lock().await;
        state.inventory = rebuild(&mut state.connection).await?;
        Ok(())
    }
    /// Read company details independently of the inventory event log.
    /// # Errors
    /// Returns storage failures or a missing settings record.
    pub async fn load_company_details(&self) -> Result<CompanyDetails, StorageError> {
        let mut state = self.state.lock().await;
        sqlx::query_as!(
            CompanyDetails,
            "SELECT business_name, tax_identifier, address, contact FROM app_settings WHERE id=1"
        )
        .fetch_one(&mut state.connection)
        .await
        .map_err(StorageError::from)
    }
    /// Validate and atomically save company details without changing appearance.
    /// # Errors
    /// Returns an invalid field or a storage failure.
    pub async fn save_company_details(
        &self,
        details: &CompanyDetails,
    ) -> Result<CompanyDetails, SettingsError> {
        let details = CompanyDetails {
            business_name: validate_field(&details.business_name, "Business name", 200)?,
            tax_identifier: validate_field(&details.tax_identifier, "Tax identifier", 64)?,
            address: validate_field(&details.address, "Address", 300)?,
            contact: validate_field(&details.contact, "Contact", 200)?,
        };
        let mut state = self.state.lock().await;
        let changed = sqlx::query!("UPDATE app_settings SET business_name=?, tax_identifier=?, address=?, contact=? WHERE id=1", details.business_name, details.tax_identifier, details.address, details.contact)
            .execute(&mut state.connection).await?.rows_affected();
        require_one_row(changed, "settings")?;
        Ok(details)
    }
    /// Read appearance independently of the inventory event log.
    /// # Errors
    /// Returns storage failures.
    pub async fn dark_theme(&self) -> Result<bool, StorageError> {
        let mut state = self.state.lock().await;
        let c = &mut state.connection;
        let value = sqlx::query_scalar!("SELECT theme FROM app_settings WHERE id=1")
            .fetch_one(&mut *c)
            .await?;
        Ok(value == "dark")
    }
    /// Save appearance without creating domain events.
    /// # Errors
    /// Returns storage failures.
    pub async fn set_dark_theme(&self, dark: bool) -> Result<(), StorageError> {
        let mut state = self.state.lock().await;
        let c = &mut state.connection;
        let theme = if dark { "dark" } else { "light" };
        let changed = sqlx::query!("UPDATE app_settings SET theme=? WHERE id=1", theme)
            .execute(&mut *c)
            .await?
            .rows_affected();
        require_one_row(changed, "settings")
    }
}
