# 11 — Recover checkout and expose pending fiscal work

Status: done on `feat-fiscal-intent`, except for work moved to later tickets. Buyer details and the other invoice snapshots are in [13](../backlog/13-arca-homologacion.md). Recording register receipts is in [14](../backlog/14-production-readiness.md). Depends on [10](10-payment-method-checkout.md) and the "before ticket 11" questions in [electronic duplicates](../../../docs/electronic-duplicates.md#pending). Build and test without live ARCA.

## Progress

**Done:**
- Checkpoint A's crash check.
- One fiscal intent for every committed order, saved in the same transaction whatever its payment method. Missing, extra or invalid fiscal records are corruption; a rebuild never creates them.
- A saved request before each call, lookup before any resend, and immutable approvals. Two tests kill the process: after saving the request, and after approval but before saving the result.
- The sending rule below, a status for each order in history, and separate counts for queued, cash and rejected orders.
- The fake ARCA, in debug builds and tests only. Debug builds use the separate `facturox-dev` database. Release builds refuse a database that contains fake approvals.
- Checked by hand on Linux on 2026-12-01 (X11 virtual display, temporary data): automatic card request, lost response found by lookup, cash left unsent, cash confirmation, and recovery after a force-quit with an unclear result. The other fake results were tested automatically only.

**Not done:** buyer details, and the seller, unit, tax, currency and voucher snapshots. These wait on the "before ticket 11" questions. A saved request currently holds only the order ID, attempt and total, **which is not enough for a real invoice**. There is no voucher numbering yet (ticket 13), and no way to record a register receipt (decision 3).

Saving the request and marking it as dispatched are one event, `DispatchStarted`. A crash at any later point is therefore treated as possibly sent, and is looked up first.

## Decisions (2026-12-01)

1. **Fake ARCA:** available in tests and debug builds, never in release builds. Every fake result is labelled.
2. **Buyer details:** optional at checkout, with "Consumidor final" when blank. Save them with the sale, before any request. They are personal data: keep them out of logs and fixtures, and protect backups. Nothing can be required above the limit until the current rule is confirmed.
3. **What starts a request:** Card and MP automatically; **Cash only after an operator confirms that the register issued no receipt.** The owner expects a separate cash register to issue and report cash sales, so sending them here too would invoice them twice. The manual request is for when the register or its printer is down.
   - Every sale still needs a fiscal document. Only who issues it differs. This is not a way to leave cash sales unreported.
   - The app **never assumes** the register issued a receipt. Each cash sale stays in a visible count until this app has an approval for it. Do not hide, expire or bulk-clear these sales.
   - The core enforces the rule (`sends_automatically`). Automatic work may look up a cash request already in progress, but never start one.
   - **Still needed before real sales:** record the register's receipt for each cash sale (such as its point of sale and number) and reconcile them, so the count can reach zero for a proven reason. The register is not confirmed yet. If there is no reporting register, Cash must be sent automatically too. See [ticket 14](../backlog/14-production-readiness.md).

## Outcome

Every committed order has exactly one detectable fiscal obligation. Local checkout uses atomic commits and history-based restart recovery. This is not offline fiscal authorization.

## Checkpoint A — Check local checkout recovery

Atomic commits, exact retries and typed save results already exist. Do not rebuild them. Check these rules after a crash, using the readable history from ticket 10:

- Keep drafts and in-flight requests in memory; no pre-commit submission journal or automatic restart replay. Commit each command and its event range with the order, read receipts back from those events, and retain exact retries while the request ID is available.
- If power or the process goes out before commit, the interrupted transaction leaves no partial order, quantity deduction or fiscal intent. Re-enter the order after restart. If the result was not shown, check committed order history first: the transaction may already have committed.
- Show a definite rejection or an unknown outcome accurately. Never dispatch fiscal work without a committed intent.

## Checkpoint B — Fiscal intent and fake adapter

- Atomically persist order (with selected method), quantity and a uniquely linked pending fiscal intent. Rebuildable projections must enumerate pending/rejected/uncertain work by order, age and reason; missing projection rows must fail or repair explicitly, not silently accept zero-row updates.
- Keep fiscal records in their own append-only log (09, decision 2), with startup checks for exactly one intent per committed order.
- Define immutable snapshots of the seller, buyer, unit of measure, tax values, currency and voucher identity, using the [archive data table](../../../docs/electronic-duplicates.md#what-to-save-with-each-sale). Save values before dispatch, and those from ARCA with its response. Do not guess unresolved values or hard-code the buyer-identification threshold.
- Add a narrow fiscal capability only where orchestration needs it. Fake outcomes: authorized, definitive rejection, pre-send failure, ambiguous timeout, lookup unavailable and lookup mismatch. No SOAP crate or credentials required yet.
- Persist immutable prepared request identity before dispatch; do network work outside SQLite transactions. Persist dispatch state before sending. A crash in that window must enter reconciliation, not blind issue. Store outcomes transactionally; authorization remains immutable.
- Separate resubmission of a definitely rejected/corrected request from reconciliation of an uncertain one. Number allocation policy must be reviewed in 13 before real requests; fake numbers do not prove a lawful production algorithm.
- UI exposes backlog and resolution status. Pending records explicitly say they are not authorized fiscal invoices. Full outages carry the documented delayed-issuance compliance warning; no CAEA.

## Acceptance

Kill the process before/after business commit, prepared-request persistence, dispatch, simulated remote authorization and result persistence. Reopen and show: no double quantity deduction or duplicated order, no missing intent, no duplicate authorization after remote success with a lost local response, and no automatic retry of a definitive rejection. Include independent-backend exact retries and changed-payload conflicts.

Rebuild projections and reopen with outstanding work; identities, backlog and command results survive. Test missing/corrupt projections, uncertain commit, failed startup recovery and stale UI completions. Fail closed with actionable diagnostics. Do not log credentials or full identifying fiscal payloads.

Keep the queue in local SQLite with restart-driven/background application orchestration, no broker/server and no side effects from event replay. Use abrupt process termination around commit to test recovery; don’t present it as a physical power-cut test. No hardware-specific fault simulation or recovery machinery. Keep ordinary write-error and backup/restore checks.
