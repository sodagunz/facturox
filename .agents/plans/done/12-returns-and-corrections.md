# 12 — Record returns without rewriting history

Status: done for local returns and simulated credit notes. Depends on [11](11-durable-recovery-and-fiscal-intent.md).

Real credit-note issuance and original-document references belong to [13](../backlog/13-arca-homologacion.md). Accountant export and verification of the sale → return → fiscal correction links belong to [14](../backlog/14-production-readiness.md).

## Scope and sequence

1. Implement a linked Return against immutable original order lines. Positive whole-unit returned quantities cannot exceed purchased quantities minus previous returns. Use captured original prices and checked centavo totals, not current catalog prices. Require an attributable reason. Read the original order and earlier returns inside the write transaction, then pass them to a pure decision function; replay enforces the same limits (09, decision 3).
2. Record disposition explicitly: resaleable quantities return to ProductQuantity; damaged/non-resaleable goods do not. Commit return facts and resulting inventory changes atomically. Duplicate commands cannot replenish twice. A manual quantity adjustment is not a substitute for a return.
3. Create durable fiscal-correction work linked to the original fiscal obligation/document. For an authorized invoice, never edit/delete it; use the verified credit-note flow. If the original is pending or uncertain, block guessing its fiscal outcome and reconcile first. Do not erase the original sale or silently net it away. Confirm the appropriate sequence and document references against official ARCA rules in 13.
4. UI shows original order, cumulative returned quantities, disposition and fiscal correction status separately. Cancelling a draft remains a no-op; it is not a return or committed-sale deletion.

## Acceptance

- Partial, full, repeated and concurrent returns cannot exceed sold quantities or original line value. Duplicate requests are harmless; changed payloads under an existing ID fail.
- Failed return commit leaves no partial stock/return facts. Restart recovery retains IDs and unresolved work.
- Catalog price/name changes do not affect original return values. Test zero-priced lines, checked overflow and mixed resaleable/damaged returns.
- Pending, rejected, uncertain and authorized original fiscal outcomes each have an explicit permitted next action; no unauthorized record appears as a credit note.
- Replay and projection rebuild reproduce order and return balances without network or printer side effects. Export links permit an accountant to follow sale → return → fiscal correction.

No exchanges engine, arbitrary discounts, gift balances or refund processing or tracking. A fiscal correction is not proof of a refund.
