# 10 — Choose Cash, Card or MP at checkout

Status: implemented on `feat-payment-method`, awaiting review and CI. Checked by hand on Linux on 2026-12-01 (X11 virtual display, software rendering, temporary database): Tab order, F8 and mouse selection, rejection of a free-only order with the draft and method kept, a mixed paid/free checkout, stock, history, and history after force-quitting and reopening. Not checked by hand: F6/F7, Wayland, "Load older orders", a locked app, Windows or macOS. Depends on [09](../done/09-domain-and-event-model.md).

## Scope

One small end-to-end feature: draft selection → validated command → immutable committed event → transactional read model → order history and replay. This records the selected method only, not payment receipt, status or settlement. `MP` means Mercado Pago; do not collect card/account details.

## Steps

1. Add a domain `PaymentMethod` with exactly Cash, Card and MP semantics. Use an exhaustive typed enum, not arbitrary strings. Require it in order commitment; no automatic Cash fallback for missing or invalid data.
2. Carry the selected method in the frontend draft. Require explicit selection before commitment; no payment confirmation step. Changing the selection has no backend effect; no method permits bypassing fiscal handling.
3. Commit the method with the order and stock deduction in the existing local atomic batch, following 09's fact design. Preserve the full selected request during uncertainty and disable duplicate/changed submissions. Preserve lines and selection on definite rejection; clear on confirmed success or draft discard. Method is locked once committed.
4. Make history readable enough to find a sale after a crash: show its local date and time, items with quantities, total and method. An ID and `Unix ms` value are not enough, and a cashier could enter the same sale twice. Format the local time in the UI and keep stored timestamps in UTC; [15](15-i18n.md) will localize the format later. Keep "Load older orders" available while changes are locked. Retain pending-fiscal wording. Do not label Card/MP provider-authorized or settled. The durable fiscal intent itself follows in 11; this intermediate slice is still not production-ready.
5. Rename `CreateOrder`/`OrderCreated` to `CommitOrder`/`OrderCommitted` in code and stored JSON. Update the saved JSON examples in `stored.rs`. **This ticket requires a database reset.**
6. Limit adjustment reasons in the core: trimmed, no control characters and a maximum length. Keep this out of replay rules.
7. Rewrite the disposable initial schema/events/read models as needed; update fixtures, SQLx metadata, README and design documentation together. No compatibility reader or historical defaulting. An incompatible old development database fails clearly and is reset only by explicit developer action.

## Acceptance tests

- All three methods independently survive event serialization/replay, reopen and projection rebuild with unchanged totals and one quantity deduction.
- Missing/unknown method is rejected, including direct backend calls; no partial order, quantity or method metadata remains on rejection.
- Exact retry returns original method/result; same operation ID with a different method returns `OperationConflict` and keeps the app locked; it is not a rejection. A second order identity cannot reuse an existing committed order identity.
- UI selection changes create no database tasks. Duplicate-click guards and stale async-result handling remain correct. Uncertain responses preserve the exact method/request; definite failure keeps the draft; success clears it once.
- Test checked arithmetic, empty orders, insufficient quantity and the confirmed positive-total rule. An all-zero order is rejected without effects; a zero-priced line in a positive-total order is allowed. Quantities remain whole units. Fiscal handling is identical for Cash/Card/MP.
- History shows each sale's local time, items, total and method, including on older pages and while changes are locked. Blank, oversized or control-character adjustment reasons are rejected, including direct backend calls; no reason at all is still allowed.
- Run workspace tests, formatting, strict Clippy and SQLx metadata checks; manually exercise keyboard selection, error state, success and history on Linux. Cross-platform GUI checks remain a launch gate.

Not included: split tender, terminal/MP APIs, tendered cash/change, settlement reconciliation, payment-method corrections, fiscal authorization or refunds.
