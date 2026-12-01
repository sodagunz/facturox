# 11 — Recover checkout and expose pending fiscal work

Status: proposed. Depends on [10](10-payment-method-checkout.md) and the "before ticket 11" questions in [electronic duplicates](../../../docs/electronic-duplicates.md#pending). Build and test without live ARCA.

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
