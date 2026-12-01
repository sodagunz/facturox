-- Recorded history: the only source of truth for products, quantities and orders.
CREATE TABLE inventory_events (
 sequence INTEGER PRIMARY KEY CHECK(sequence > 0),
 payload BLOB NOT NULL,
 occurred_at INTEGER NOT NULL CHECK(occurred_at >= 0),
 operation_id TEXT NOT NULL REFERENCES inventory_commands(id) DEFERRABLE INITIALLY DEFERRED
) STRICT;
-- Retry identity. Receipts are read back from the recorded event range.
CREATE TABLE inventory_commands (
 id TEXT PRIMARY KEY,
 command TEXT NOT NULL,
 first_sequence INTEGER NOT NULL CHECK(first_sequence > 0),
 last_sequence INTEGER NOT NULL CHECK(last_sequence >= first_sequence)
) STRICT;
-- Guard against accidental edits, not deliberate tampering. The insert triggers
-- also stop INSERT OR REPLACE, which does not fire delete triggers by default.
CREATE TRIGGER inventory_events_no_update BEFORE UPDATE ON inventory_events
BEGIN SELECT RAISE(ABORT, 'inventory_events is append-only'); END;
CREATE TRIGGER inventory_events_no_delete BEFORE DELETE ON inventory_events
BEGIN SELECT RAISE(ABORT, 'inventory_events is append-only'); END;
CREATE TRIGGER inventory_events_append BEFORE INSERT ON inventory_events
WHEN NEW.sequence IS NOT (SELECT COALESCE(MAX(sequence), 0) + 1 FROM inventory_events)
BEGIN SELECT RAISE(ABORT, 'inventory_events must be appended in sequence'); END;
CREATE TRIGGER inventory_commands_no_update BEFORE UPDATE ON inventory_commands
BEGIN SELECT RAISE(ABORT, 'inventory_commands is append-only'); END;
CREATE TRIGGER inventory_commands_no_delete BEFORE DELETE ON inventory_commands
BEGIN SELECT RAISE(ABORT, 'inventory_commands is append-only'); END;
CREATE TRIGGER inventory_commands_no_replace BEFORE INSERT ON inventory_commands
WHEN EXISTS (SELECT 1 FROM inventory_commands WHERE id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'inventory_commands is append-only'); END;
-- Rebuildable index of OrderCommitted events, for history pages and duplicate IDs.
CREATE TABLE orders (
 sequence INTEGER PRIMARY KEY REFERENCES inventory_events(sequence),
 id TEXT NOT NULL UNIQUE
) STRICT;
-- Rebuildable index of ReturnRecorded events and the orders they refer to.
CREATE TABLE returns (
 sequence INTEGER PRIMARY KEY REFERENCES inventory_events(sequence),
 id TEXT NOT NULL UNIQUE,
 order_sequence INTEGER NOT NULL REFERENCES inventory_events(sequence)
) STRICT;
CREATE INDEX returns_by_order ON returns(order_sequence, sequence);
-- Each return also has exactly one correction obligation in the fiscal log,
-- written in the same transaction.
-- Fiscal history, separate from inventory. Each committed order has exactly one
-- intent, written in the same transaction whatever its payment method.
CREATE TABLE fiscal_events (
 sequence INTEGER PRIMARY KEY CHECK(sequence > 0),
 payload BLOB NOT NULL,
 occurred_at INTEGER NOT NULL CHECK(occurred_at >= 0)
) STRICT;
CREATE TRIGGER fiscal_events_no_update BEFORE UPDATE ON fiscal_events
BEGIN SELECT RAISE(ABORT, 'fiscal_events is append-only'); END;
CREATE TRIGGER fiscal_events_no_delete BEFORE DELETE ON fiscal_events
BEGIN SELECT RAISE(ABORT, 'fiscal_events is append-only'); END;
CREATE TRIGGER fiscal_events_append BEFORE INSERT ON fiscal_events
WHEN NEW.sequence IS NOT (SELECT COALESCE(MAX(sequence), 0) + 1 FROM fiscal_events)
BEGIN SELECT RAISE(ABORT, 'fiscal_events must be appended in sequence'); END;
-- Rebuildable: each order's latest fiscal event and what happens next.
CREATE TABLE fiscal_status (
 order_sequence INTEGER PRIMARY KEY REFERENCES inventory_events(sequence),
 latest_sequence INTEGER NOT NULL UNIQUE REFERENCES fiscal_events(sequence),
 stage TEXT NOT NULL CHECK(stage IN ('queued','cash_unconfirmed','rejected','authorized'))
) STRICT;
CREATE INDEX fiscal_status_unresolved ON fiscal_status(stage, order_sequence) WHERE stage <> 'authorized';
CREATE TABLE app_settings (
 id INTEGER PRIMARY KEY CHECK(id=1),
 theme TEXT NOT NULL CHECK(theme IN ('light','dark')),
 business_name TEXT NOT NULL DEFAULT '',
 tax_identifier TEXT NOT NULL DEFAULT '',
 address TEXT NOT NULL DEFAULT '',
 contact TEXT NOT NULL DEFAULT ''
) STRICT;
INSERT INTO app_settings(id,theme) VALUES (1,'light');
