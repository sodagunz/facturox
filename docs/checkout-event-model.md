# Checkout event model

Design from [ticket 09](../.agents/plans/done/09-domain-and-event-model.md), agreed 2026-12-01. The order, payment method, fiscal intent, and request and recovery steps are implemented with a fake service; real ARCA requests, returns and printing are not. [Fiscal log](database.md#fiscal-log) describes current behavior: preparing and dispatching are one step, and an unavailable lookup stays Uncertain. **Confirmed scope: whole units only; an order total must be positive.** Cash, Card and MP are the requested methods. Cash, Card and MP are order metadata only; payment processing and confirmation are out of scope.

## What commits together

```mermaid
flowchart TD
    D[Draft: lines and optional method] --> C[Submit exact checkout]
    C --> O
    subgraph TX[One SQLite write transaction]
        O[OrderCommitted: captured lines and method]
        O --> Q[Update product quantities]
        O --> F[Record linked fiscal intent in ticket 11]
        O --> R[Save command result and required projections]
    end
    F --> A[Authorize or reconcile outside transaction]
    A --> P[Deliver or reprint existing authorized document]
```

A committed **Order** is the local sale; no duplicate `Sale` entity. The selected method is not a claim that funds were received or settled. A draft can be discarded without changing quantities. Choose one method explicitly; no default, paid status, refund ledger or provider API. A future method correction would append an attributable fact without changing the original order or moving money.

```rust
// Illustrative types, not an API or serialized schema.
enum PaymentMethod { Cash, Card, Mp }

struct CommitOrder {
    order_id: OrderId,
    lines: Vec<OrderLine>, // product ID, captured name, unit centavos, whole units
    payment_method: PaymentMethod,
}

struct OrderCommitted {
    order: CommitOrder, // captured values, not a reference back to the draft
    recorded_at: Timestamp,
}
```

Require unique nonempty lines, positive quantities, checked integer-centavo arithmetic and total `> 0`. An entirely free basket cannot enter checkout. Zero-priced lines are allowed in a positive-total order. They [conflict with the archive format](electronic-duplicates.md#zero-priced-lines-conflict-with-annex-v), which must be settled before real sales. Do not invent a fiscal classification for samples. Validate captured name and price against the current catalog on submission; stale quotes require review, not silent repricing. Replay uses captured values, not current prices. Quantity cannot go negative; the entire order fails if any line is short.

## Commands and facts

| Command / owner | Fact and key data | Required effects / view |
|---|---|---|
| Create product / Inventory | `ProductCreated`, optional `ProductQuantityAdjusted` with opening delta | Catalog and opening quantity together |
| Adjust quantity / Inventory | `ProductQuantityAdjusted`: product ID, signed delta, reason if supplied | Checked nonnegative balance |
| Commit order / Inventory + checkout service | `OrderCommitted`: ID, captured lines, method, recording time; linked `IntentRecorded` from 11 | History and quantity changes, one pending obligation per sale |
| Prepare and dispatch / fiscal workflow | `FiscalRequestPrepared`: intent/attempt IDs, exact request, proposed voucher identity; `FiscalDispatchStarted` before I/O | Durable evidence for lookup and restart |
| Record fiscal outcome / fiscal workflow | Authorized, definitively rejected or uncertain; retain attempt and evidence | Backlog or immutable authorized document |
| Record return / Inventory + returns service | `ReturnRecorded`: original order/lines, quantities, disposition, reason | Cap cumulative returns; add back only resaleable items; track correction work |
| Print / delivery workflow | Print attempt/result referring to authorized document | Retry the same document, not authorization |

`OrderCommitted` itself explains the deduction; don't also emit manual quantity adjustments for it. Keep fiscal and print state out of the cached Inventory. Fiscal facts use their own append-only log, with startup checks for exactly one intent per committed order; the first intent is saved in the same transaction as the sale. Returns read the original order and earlier returns inside the write transaction, because Inventory does not hold past orders. Replay enforces the same limits. Operation ID identifies an exact local submission; order ID identifies the sale; intent ID identifies outstanding fiscal work; attempt ID identifies a prepared request; voucher identity identifies a fiscal document in its external series. These need not all be independently generated (the original intent can be keyed by order ID). Recording time is not the legal issue date.

```text
begin immediate
    return recorded result if operation ID and exact payload match
    return a conflict (not a rejection) if the operation ID has different contents
    validate against authoritative Inventory; stage facts without mutating cache
    append facts, update required projections, save command and event range
commit
publish staged state only after commit
```

Keep drafts and in-flight requests in memory. An exact retry can use the same operation ID while the app still has it; the command and its event range commit with the order, and the receipt is read back from those events. After power loss or a crash, check recent committed orders if no result was shown. Re-enter only if the order did not commit. An interruption before commit leaves no partial order, quantity deduction or intent. If SQLite cannot write, show the error and do not dispatch fiscal work without a committed intent.

## Fiscal uncertainty and other boundary cases

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Prepared: Persist exact request
    Prepared --> Dispatching: Persist marker before send
    Dispatching --> Authorized: Matching authorization
    Dispatching --> Rejected: Definitive rejection
    Dispatching --> Uncertain: Ambiguity or restart
    Uncertain --> Authorized: Matching authoritative lookup
    Uncertain --> NeedsAttention: Unavailable or conflicting lookup
    NeedsAttention --> Uncertain: Resume lookup
    Rejected --> Prepared: Explicit corrected attempt
```

An unavailable lookup is not proof of failure. Only the verified ARCA contract in 13 can justify resubmission after consultation; retain prior attempts rather than overwriting evidence. A known pre-send failure can resume preparation if there is reliable evidence no request left the app. Authoritative evidence is needed to link a Comprobantes en Línea document to the same sale; hold automatic issuance while the link is unresolved. Full outages leave visible pending obligations: delayed issuance is a known compliance gap, not offline authorization or CAEA. See the [brief](../project-brief.md) for the dated regulatory baseline and unresolved archive requirements.

| Scenario | Expected result |
|---|---|
| Stale price or last unit already sold | No partial commit. Preserve draft for review. |
| Crash before business commit / lost response after commit | No partial facts before commit; after it, original result, one deduction and one intent. After restart, inspect committed history before re-entering. |
| Full Internet outage | Local order is visible as pending; never display or print it as authorized. |
| ARCA accepted, response lost | Reconcile the exact request and voucher before deciding whether issuance can proceed. |
| Partial damaged return | Record return against original line at original price, without restocking; record fiscal correction separately. Reconcile an uncertain original before issuing a correction. |
| Printer unplugged | Authorization remains intact; retry delivery. Unknown printer outcome may mean a duplicate physical copy. |

Rebuild projections from authoritative facts without sending or printing. Keep command results intact across rebuilds. Reject invalid historical facts and inconsistent links; do not silently skip a required projection update. In 10, land the positive-total checkout slice; in 11, check restart recovery using order history and commit each initial fiscal intent atomically with the sale. Neither intermediate slice is a production release.

Pre-production only: rewrite the initial migration, event/request payloads, projections and fixtures together and regenerate SQLx metadata. Fail on incompatible files; reset only explicit disposable databases per [database development](database.md). No version fields, upcasters or generic event crate. Before real records, establish tested non-destructive upgrades and restore/reconciliation.
