# 09 — Model checkout, payment, inventory and fiscal facts

Status: decisions recorded 2026-12-01, with **one left for the owner: zero-priced lines** (below). Whole-unit quantities and positive order totals are confirmed. See the [event model](../../../docs/checkout-event-model.md) for diagrams, Rust sketches and transaction scenarios. First ticket in the [delivery sequence](README.md).

## Outcome

Agree on business vocabulary, event facts and transaction ownership before expanding the current three-event Inventory. Produce a scenario-backed model, not a generic event framework or broad code scaffold.

## Proposed simple model

- Retain Product, ProductQuantity, Inventory, Draft order and Order vocabulary. A committed Order is the local sale record, not proof of electronic payment settlement or fiscal authorization. Avoid adding a second Sale entity carrying identical data.
- Retain memory-only drafts and no reservations for now. Discarding a draft has no inventory/payment/fiscal effect. Document lost drafts on restart rather than quietly promising durable drafts.
- Each committed Order has immutable line snapshots, checked centavo total, one required PaymentMethod (`Cash`, `Card`, `Mp`; UI `Cash`, `Card`, `MP`). No implicit default method. It is order metadata, not confirmation of payment.
- Selection stays in the draft until commitment records the method on the order. No split payments, credit tabs, fees, card data, provider tokens, change calculation or payment API in this slice. A method correction after commitment must be an attributable correction fact, not an overwritten order; defer its command unless needed.
- ProductQuantity deduction, Order commitment with its method and one linked pending FiscalIntent must become one local transaction. No payment or refund lifecycle is in scope.
- FiscalIntent is the durable obligation to resolve fiscal handling for that order; it is not an invoice or an allocated voucher number. FiscalDocument is the exact request identity and eventual authorized/rejected outcome. PrintJob is separate delivery work. Local command identity, order identity, intent identity, voucher identity and print identity serve different purposes.
- Preserve one inventory consistency boundary for catalog/quantity checks and order commitment initially. Keep fiscal attempts/documents separate from the ever-growing Inventory value; link by stable order/intent IDs and coordinate initial facts in one SQLite transaction. Do not add all SOAP/print history to every cloned Inventory snapshot.
- Returns link to original order lines and create explicit compensations. Returning goods and authorizing a credit note are separate facts; refunds are outside the app. Neither a stock adjustment nor deleting an order is a return.

Confirmed: whole units only; reject orders whose checked total is zero. Zero-priced lines in a positive-total order were confirmed earlier, but are open again (below). Cash, Card and MP are the requested methods. No operator payment confirmation is required. Weighted goods are out of scope for now.

## Decisions (2026-12-01)

1. **Names:** use `CommitOrder` and `OrderCommitted`, matching the glossary's "committed order". Ticket 10 renames `CreateOrder`/`OrderCreated` in code and stored JSON, along with its other format change.
2. **Fiscal records:** keep them in their own append-only log, not in `inventory_events`. Save the first fiscal intent in the same transaction as the sale. Startup currently requires commands to cover every inventory event, so the fiscal log needs its own checks, including exactly one intent per committed order.
3. **Returns:** `Inventory` does not hold past orders. Inside the write transaction, read the original order and its earlier returns, then pass them to a pure decision function. Replay must enforce the same limits from recorded facts. Do not put all past orders back into `Inventory`.
4. **Restart recovery:** no pre-commit journal. The cashier checks order history, so ticket 10 must make it readable.
5. **Archive data:** save what the [electronic duplicate](../../../docs/electronic-duplicates.md) needs when the sale and fiscal request are recorded. Never rebuild it from current settings or products.

**Open, owner decision:** should checkout reject zero-priced lines? Annex V does not accept a unit price of zero for a normal sold item. Recommendation: reject them for now. Until this is decided, current code still allows them; **do not start ticket 10's price validation**. See [the conflict](../../../docs/electronic-duplicates.md#zero-priced-lines-conflict-with-annex-v).

## Work

1. Walk scenarios with commands, facts, state transitions, rejection rules and crash points: ordinary checkout; SQLite write failure; insufficient stock; stale price; duplicate click; crash before/after commit; restart after lost receipt; full outage; ambiguous ARCA response; partial return; damaged return; printer failure; external fallback issuance.
2. Write a command/event matrix with owner, identifiers, payload snapshots, timestamps, invariants and required read models. Start with current `ProductCreated`, `ProductQuantityAdjusted`, `OrderCreated`; record the method in the order fact without a separate payment fact. Do not duplicate facts merely to look event-driven.
3. Specify FiscalIntent states and the document attempt lifecycle: pending → prepared → dispatching → authorized/rejected/uncertain; restart from dispatching reconciles before resubmission. Define definitive rejection versus transport uncertainty, correction links and legal issue date versus recording time. A lookup failure is not evidence that authorization failed.
4. Define required transactional projections, command-journal semantics and historical replay checks. Keep network/printing outside replay and outside write transactions. An event position is ordering, not schema versioning. Rebuilds must not erase unresolved work or command identities.
5. Separate catalog editing from historical pricing; choose an explicit stale-draft re-confirmation policy before adding price edits. Keep checked integer centavos and whole units; do not introduce floating-point monetary values.
6. Update `GLOSSARY.md` with agreed business terms only, `docs/catalog-design.md`/`docs/database.md` with technical decisions, and current-status wording in the brief/agent guidance. Preserve dated regulatory research and unresolved gates. Mark old plans superseded or unverified rather than claiming completion by folder name.

## Acceptance

- Reviewable state diagrams, command/event matrix and transaction table cover the scenarios above; every external-effect uncertainty has an owner and recovery transition.
- Carry the confirmed whole-unit and positive-total rules into ticket 10. Review the proposed nonnegative quantity and append-only method correction policies before implementation.
- Map every new concept to one upcoming feature and defer concepts with no concrete use. No public event library, versioning/upcasters or hypothetical remote backend.
- Document the coordinated development schema reset and pre-production compatibility boundary. No actual data deletion is required to finish this design ticket.
- Selected method, pending fiscal issuance, authorized invoice and printed copy cannot be confused in vocabulary or UI labels.
