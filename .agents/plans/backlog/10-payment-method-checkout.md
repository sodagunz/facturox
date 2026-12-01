# 10 — Choose Cash, Card or MP at checkout

Status: proposed. Depends on approved [09](09-domain-and-event-model.md).

## Scope

One small end-to-end feature: draft selection → validated command → immutable committed event → transactional read model → order history and replay. This records the selected method only, not payment receipt, status or settlement. `MP` means Mercado Pago; do not collect card/account details.

## Steps

1. Add a domain `PaymentMethod` with exactly Cash, Card and MP semantics. Use an exhaustive typed enum, not arbitrary strings. Require it in order commitment; no automatic Cash fallback for missing or invalid data.
2. Carry the selected method in the frontend draft. Require explicit selection before commitment; no payment confirmation step. Changing the selection has no backend effect; no method permits bypassing fiscal handling.
3. Commit the method with the order and stock deduction in the existing local atomic batch, following 09's fact design. Preserve the full selected request during uncertainty and disable duplicate/changed submissions. Preserve lines and selection on definite rejection; clear on confirmed success or draft discard. Method is locked once committed.
4. Display the recorded method in history and retain pending-fiscal wording. Do not label Card/MP provider-authorized or settled. The durable fiscal intent itself follows in 11; this intermediate slice is still not production-ready.
5. Rewrite the disposable initial schema/events/read models as needed; update fixtures, SQLx metadata, README and design documentation together. No compatibility reader or historical defaulting. An incompatible old development database fails clearly and is reset only by explicit developer action.

## Acceptance tests

- All three methods independently survive event serialization/replay, reopen and projection rebuild with unchanged totals and one quantity deduction.
- Missing/unknown method is rejected, including direct backend calls; no partial order, quantity or method metadata remains on rejection.
- Exact retry returns original method/result; same operation ID with a different method is rejected. A second order identity cannot reuse an existing committed order identity.
- UI selection changes create no database tasks. Duplicate-click guards and stale async-result handling remain correct. Uncertain responses preserve the exact method/request; definite failure keeps the draft; success clears it once.
- Test checked arithmetic, empty orders, insufficient quantity and the confirmed positive-total rule. An all-zero order is rejected without effects; a zero-priced line in a positive-total order is allowed. Quantities remain whole units. Fiscal handling is identical for Cash/Card/MP.
- Run workspace tests, formatting, strict Clippy and SQLx metadata checks; manually exercise keyboard selection, error state, success and history on Linux. Cross-platform GUI checks remain a launch gate.

Not included: split tender, terminal/MP APIs, tendered cash/change, settlement reconciliation, payment-method corrections, fiscal authorization or refunds.
