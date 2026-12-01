# 11 — Recover checkout and expose pending fiscal work

Status: proposed. Depends on [10](10-payment-method-checkout.md). Build and test without live ARCA.

## Outcome

Every committed order has exactly one detectable fiscal obligation. Local checkout uses atomic commits and history-based restart recovery. This is not offline fiscal authorization.

## Checkpoint A — Local checkout recovery

- Keep drafts and in-flight requests in memory; no pre-commit submission journal or automatic restart replay. Persist successful command receipts with the order and retain exact retries while the request ID is available.
- If power or the process goes out before commit, the interrupted transaction leaves no partial order, quantity deduction or fiscal intent. Re-enter the order after restart. If the result was not shown, check committed order history first: the transaction may already have committed.
- Show a definite rejection or an unknown outcome accurately. Never dispatch fiscal work without a committed intent.

## Checkpoint B — Fiscal intent and fake adapter

- Atomically persist order (with selected method), quantity and a uniquely linked pending fiscal intent. Rebuildable projections must enumerate pending/rejected/uncertain work by order, age and reason; missing projection rows must fail or repair explicitly, not silently accept zero-row updates.
- Add a narrow fiscal capability only where orchestration needs it. Fake outcomes: authorized, definitive rejection, pre-send failure, ambiguous timeout, lookup unavailable and lookup mismatch. No SOAP crate or credentials required yet.
- Persist immutable prepared request identity before dispatch; do network work outside SQLite transactions. Persist dispatch state before sending. A crash in that window must enter reconciliation, not blind issue. Store outcomes transactionally; authorization remains immutable.
- Separate resubmission of a definitely rejected/corrected request from reconciliation of an uncertain one. Number allocation policy must be reviewed in 13 before real requests; fake numbers do not prove a lawful production algorithm.
- UI exposes backlog and resolution status. Pending records explicitly say they are not authorized fiscal invoices. Full outages carry the documented delayed-issuance compliance warning; no CAEA.

## Acceptance

Kill the process before/after business commit, prepared-request persistence, dispatch, simulated remote authorization and result persistence. Reopen and show: no double quantity deduction or duplicated order, no missing intent, no duplicate authorization after remote success with a lost local response, and no automatic retry of a definitive rejection. Include independent-backend exact retries and changed-payload conflicts.

Rebuild projections and reopen with outstanding work; identities, backlog and command results survive. Test missing/corrupt projections, uncertain commit, failed startup recovery and stale UI completions. Fail closed with actionable diagnostics. Do not log credentials or full identifying fiscal payloads.

Keep the queue in local SQLite with restart-driven/background application orchestration, no broker/server and no side effects from event replay. Use abrupt process termination around commit to test recovery; don’t present it as a physical power-cut test. No hardware-specific fault simulation or recovery machinery. Keep ordinary write-error and backup/restore checks.
