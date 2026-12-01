# 14 — Close production gates and rehearse shop operation

Status: proposed launch-gate plan, not a single implementation PR. Depends on 10–13 for completion; start official archive research alongside 09/13. Track each checkpoint separately with evidence and unresolved blockers.

## A. Regulatory and archival contract

Start with the [electronic duplicates review](../../../docs/electronic-duplicates.md) and close every item under "Pending". Its write-once media, second copy more than 200 m away and 15-day deadline are **separate from backups**. Before real sales, settle how to archive free items, or stop allowing them.

Create a dated regulatory register separating verified official text, interpretation and operator/accountant confirmation. Start from [consolidated RG 4290](https://biblioteca.arca.gob.ar/search/query/norma.aspx?p=t:RAG%7Cn:4290%7Co:3%7Ca:2018%7Cf:02/08/2018), particularly art. 10 and its annex, then read the applicable full RG 3685 technical annexes and amendments. Resolve actual activity applicability, electronic duplicate formats, integrity, retention, generation timing, storage and any submission obligations. JSON/PDF/event persistence alone is not proof of compliance. Record source/date and test obligations; unresolved applicability/format questions block launch.

Verify taxpayer/activity/Factura C eligibility, points of sale, certificate delegation, identification thresholds, legal dates, invoice/credit-note content, QR and provincial/accountant export requirements against current official sources and the actual registration. Keep taxpayer identifiers and addresses outside repository documentation. Reuse the brief's dated source list as a starting point, not fresh verification.

Implement the verified archive format with deterministic fixtures and a validator/round-trip test. Capture required evidence before sending fiscal requests; never retrofit missing mandatory data by inventing it. Treat backup and statutory archive as related but different requirements.

**Cash register:** the app does not send Cash automatically, because a separate register is expected to issue and report those sales (ticket 11, decision 3). Before real sales:
- Confirm the register exists, is an authorized fiscal controller for this taxpayer, and reports as required. Confirm that this shop may use it alongside web-service invoicing, with separate points of sale. The brief says RG 4290 arts. 6–7 allow both; recheck this for the shop.
- Record and reconcile its receipt for each cash sale. Check regularly for cash sales with no document and for sales with two.
- Write the procedure for when it is down, including what to do if it may have issued a receipt.
- **If any of this cannot be confirmed, send Cash automatically like Card and MP, or block launch.**

## B. Safe invoice output and hardware

Render only persisted authorized document snapshots with verified mandatory fields and QR. Separate conspicuous non-fiscal/pending output; it must never look authorized. Persist print jobs and attempts separately from authorization. Retry/reprint the same immutable document, never reissue. A lost printer acknowledgement may mean a physical duplicate; show that uncertainty and copy status rather than claiming exactly-once paper output.

Verify the reported HPRT TP 585 POS model, connection, paper width, drivers/protocol, accents, QR readability, cutting and actual deployment OS before choosing a printer dependency. Scanner remains TBD. Exercise keyboard-only checkout and real scanning; preserve leading-zero barcodes and prevent duplicate scan submissions. No speculative device framework.

## C. Backup, restore and exit

Implement SQLite-aware consistent backups, encryption and an off-machine destination without requiring a hosted service. Agree recovery-point/time objectives, retention, key custody and a restore procedure usable without the developer. Do not copy only a live main database while ignoring WAL.

Restore to another disposable directory/machine; verify event replay, projections, settings, unresolved work and deduplication. Reconcile ARCA after restore before issuing: the backup may predate remote authorizations. A restored database must not blindly reuse old voucher numbers.

Export products, quantities, orders, payment methods, returns, fiscal identities/status and correction links with stable IDs, precise amounts and documented encoding. Demonstrate a commercial-POS/accountant handoff format without requiring the event log to be understood.

## D. Host security, usability and failure rehearsals

Reopen plan 08's unresolved threat model: who may change issuer configuration, credentials, stock adjustments and correction facts; OS accounts/local database access; minimal app authorization and recovery if warranted. No ornamental password system that claims to protect an unlocked host/database. Audit sensitive changes and preserve original authorized issuer identity.

Exercise native Linux, Windows and macOS artifacts; record actual OS/results. CI compilation is not a hardware test. Test disk-full, permission-denied, kill-before/after commit, damaged projections, corrupt log, printer unplugging, expired certificate, unavailable WSAA/WSFE, total outage and restored stale backup. Record failure boundaries and recovery evidence; don't present process-kill tests as power-loss or failed-disk proof.

Review shop needs deferred for simplicity: weighted goods, editable prices and stale drafts, method corrections, scanner, returns operator sequence. Implement only requirements confirmed necessary, but explicitly block launch if the real shop cannot operate with the restrictions.

## E. Operator runbook and launch decision

Write short procedures for normal checkout and method selection, closing/reconciliation, backups/restores, printer loss, rejected/uncertain invoices, externally issued fallback documents, returns and support unavailability. Include pending-backlog age/visibility, certificate expiry and backup-failure warnings without sensitive logs.

Document Comprobantes en Línea fallback only when Internet/ARCA are usable. Full-outage local records and delayed invoicing remain an acknowledged compliance gap, not compliant contingency. No CAEA is planned. Record explicit owner acceptance of this limitation; it does not waive other production gates.

Before the first real transaction: resolve every legal gate; verify registered configuration and authorized output; demonstrate archive validation, encrypted off-machine restore, external reconciliation and migration/export; freeze the persisted contract and approve a non-destructive upgrade policy. Remove development-reset instructions from operator paths. Record go/no-go evidence and remaining risks. Never infer approval from passing tests or tickets residing in `done/`.
