# Database development and recovery

SQLite persistence is private to `facturox-core`. The application opens one backend at startup. WAL, synchronous FULL, foreign keys and a five-second busy timeout are configured. Use a local filesystem, not network sharing.

## Inventory events and transactions

The authoritative `inventory_events` table is one contiguous Inventory event sequence. Each row records its `sequence`, command identifier, recording timestamp and JSONB payload. `sequence` is an event position, not a schema version. Gaps, unknown event types, unknown or missing payload fields and invalid payloads fail closed. No schema-version fields are stored. The private `stored` module owns the JSON format separately from domain types; its saved examples are tests of that format. Nullable keys must be present. Every order must have a payment method of `Cash`, `Card` or `Mp`; a missing or unknown one fails, with no default.

`BEGIN IMMEDIATE` covers the event-head check, authoritative domain decision, event append, order index and command record. The backend stages changes in memory and publishes them only after commit succeeds. It replays when opening the database or detecting another writer's event position; normal commands use the committed in-memory aggregate, which holds products and quantities but no past orders. An order's timestamp is captured once by the backend and replayed as data, not recomputed.

Product creation and its optional opening ProductQuantity adjustment form one atomic event batch. `OrderCommitted` records its line snapshots and payment method, and directly deducts those quantities; there is no separate deduction event. Products and quantities have no table: they come only from events. Company details and appearance are stored separately from Inventory events.

`orders` is a rebuildable index (`sequence`, `id`) of `OrderCommitted` events, not a second copy of them. It serves history pages of 50 orders in commit order, newest first, and duplicate order ID checks. Opening the app checks it against the log. If only the index or `fiscal_status` is wrong, the app rebuilds both in one transaction after the whole log passes its checks, and tells the operator. `Backend::rebuild_projections` does the same explicitly. A running backend that reloads after another writer fails instead of repairing. Every expected write must affect exactly one row, or the transaction rolls back.

Exact retries decode the recorded command strictly and compare its value, not its JSON text. The receipt is read back from the recorded event range (`first_sequence` to `last_sequence`) rather than stored. `ExecuteError` states what is known:

| Result | Meaning | Frontend |
|---|---|---|
| `Rejected` | Refused; this operation is not recorded | Keep draft, unlock |
| `NotCommitted` | This attempt failed before COMMIT. Says nothing about earlier attempts | Keep draft, unlock; retry once first if storage was unavailable |
| `CommitUnknown` | COMMIT failed or its outcome is unclear | Retry the identical request once, then lock |
| `OperationConflict` | The ID is recorded with different contents | Lock |
| `RecordedUnreadable` | The ID is recorded but its record cannot be read | Lock |

If a retry after `CommitUnknown` returns `NotCommitted`, the overall result is still unknown. Errors are classified by phase in `Backend::execute`; do not add automatic conversions into `ExecuteError`. Other calls return `StorageError`, which separates unavailable, corrupt and incompatible databases. Older history can be loaded while changes are locked. Commands do not require a caller revision or a conflict-refresh handshake. A confirmed draft is cleared before automatic resynchronization after missing committed events. Failed synchronization leaves changes locked and shows a data error.

Triggers block updates, deletes and replacement of rows in `inventory_events` and `inventory_commands`, and events must be appended in sequence. This prevents accidental edits, not deliberate tampering. On open, replay and rebuild, command ranges must cover the whole log exactly once, which detects missing tail events even within a batch. It **cannot** detect an old restore, or a tail whose commands were removed too; that needs a separate trusted checkpoint. Head checks assume old rows are not edited in place. Reopen or explicitly rebuild to validate the entire log after maintenance.

`inventory_events.payload` is a SQLite JSONB BLOB. Rust serializes JSON text, writes it through `jsonb(?)`, and reads it back through `json(payload)` after checking `json_valid(payload, 8)`. SQLite's binary encoding is opaque to Rust; it is not UTF-8 JSON bytes. Recorded commands remain JSON text.

For debugging in a SQLite shell:

```sql
SELECT sequence, operation_id, json(payload)
FROM inventory_events
ORDER BY sequence;

SELECT o.id, json_extract(e.payload, '$.OrderCommitted.lines')
FROM orders o JOIN inventory_events e USING (sequence);
```

SQL JSON functions accept the JSONB payload directly; `json(payload)` is useful when you want readable text.

## Fiscal log

`fiscal_events` is a separate append-only log with its own `sequence`, strict JSONB payloads and triggers. Each event holds an order ID and one fact. The first is always `IntentRecorded`: an obligation, not an invoice. It is written in the order's transaction for every payment method, so neither can be saved without the other.

| Fact | Order's new status | What happens next |
|---|---|---|
| `IntentRecorded` | Pending | Card and MP: sent automatically. Cash: waits for an operator |
| `DispatchStarted` | Dispatching | Committed before the call. If interrupted, look it up |
| `NotSent` | Pending, with a reason | Never sent, or conclusively never issued. Same as Pending |
| `Uncertain` | Uncertain | Look it up; never resend directly |
| `NeedsAttention` | Needs attention | Lookup details did not match. Only a matching lookup can resolve it |
| `Rejected` | Rejected | Waits for an operator |
| `Authorized` | Authorized | Final |

The attempt number is the `sequence` of its `DispatchStarted` event. It is not a voucher number. No transaction stays open during a call to the service, so checkout remains available. If the request cannot be saved, nothing is sent. If its result cannot be saved, the attempt stays open and is looked up next time. A failed lookup changes nothing. One invoicing pass runs at a time in each process, but **other processes are not locked out**; ticket 13 must fix this before real requests.

Opening and rebuilding check every step, each request's total, and that each `OrderCommitted` has exactly one intent, in the same order and with the same time. **Anything missing, extra or invalid is corruption, and the app will not open.** Rebuilds never create fiscal events. `fiscal_status` can be rebuilt: it points to each order's latest event and stores its stage for counts and work queues.

The fake ARCA is compiled only in debug builds. It saves approvals as files in `facturox-dev/fake-arca`, outside the database, so they survive restarts like a remote service's records. Release builds refuse a database that contains fake approvals. **When you reset the debug database, delete that folder too.**

## Application database

`Backend::open_default()` uses the platform application-data directory. **Debug builds use `facturox-dev` instead of `facturox` in these paths**, so development cannot touch shop data:

- Linux: `$XDG_DATA_HOME/facturox/db.sqlite`, normally `~/.local/share/facturox/db.sqlite`.
- macOS: `~/Library/Application Support/facturox/db.sqlite`.
- Windows: `%APPDATA%\facturox\data\db.sqlite`.

The initial migration was rewritten during development, most recently for `fiscal_events` and `fiscal_status`. Previous schemas are intentionally incompatible; there is no automatic deletion or conversion. Before resetting any development database, stop every process that has it open and handle its `-wal` and `-shm` sidecars together. Preserve a verified backup if any data matters. **Never use this reset workflow on real transactions**; design and verify a migration or export instead.

Draft orders and pending frontend requests are memory-only. After a crash or restart, inspect order history before re-entering an operation whose result was uncertain.

## SQLx query validation

Local builds default to `SQLX_OFFLINE=false` in `.cargo/config.toml` and validate queries against the schema database. The devenv shell provides `sqlx` and `cargo sqlx`, and sets `DATABASE_URL` to the absolute path of `target/sqlx-schema.sqlite3`. It does not point at the application's database. CI platform builds override `SQLX_OFFLINE=true` to use checked-in `.sqlx/` metadata; the separate metadata-check job stays online. To regenerate metadata, enter the shell and recreate the disposable schema database from the workspace root:

```sh
devenv shell
mkdir -p target
rm -f target/sqlx-schema.sqlite3 target/sqlx-schema.sqlite3-wal target/sqlx-schema.sqlite3-shm
cargo sqlx database setup --source facturox-core/migrations
cargo sqlx prepare --workspace -- --all-targets
cargo sqlx prepare --check --workspace -- --all-targets
```

Commit the regenerated `.sqlx/` metadata with query changes. CI checks it against a fresh migrated database. Never prepare queries against shop data. SQLx 0.9 migrations use `run_direct` to avoid its generic `Acquire` lifetime limitation and keep backend opening Send for native tasks.

## Recovery validation

Tests cover pure decisions/replay, invalid quantities and prices, duplicate lines and order IDs, atomic opening batches, strict storage decoding at every level, order index damage and rebuilds, history paging, injected write failures and zero-row writes, commit failure, write-lock timeout, append-only guards, command/event mismatches, invalid-JSONB/event and sequence-gap rejection, incompatible schemas, exact retries after reopening, current-state validation, cache synchronization, settings and independent writers competing for the final available unit. They also cover missing, extra and mismatched fiscal intents, invalid fiscal steps, every fake ARCA result, simultaneous invoicing passes, and failures while saving a request or its result. A process is also killed after saving a request, and again after approval but before saving the result; both end with one document. A subprocess is killed after all of a real checkout's writes but before COMMIT, and again after COMMIT. Retrying after either leaves one sale, one stock deduction and one intent.

Tests do not simulate disk hardware failure, power loss on every filesystem, disk-full conditions or verified off-machine restore. These remain production rehearsal gates. Back up through SQLite's backup facility or a quiesced consistent copy including required WAL state; do not copy only a live database file. Protect backups and rehearse restores before production.
