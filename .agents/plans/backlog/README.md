# Next delivery plans

Updated 2026-12-01. Nothing here implies production approval.

## Current baseline

Based on `refactor-correctness` at `caa3ab8`, which is stacked on `feat-fzf-products`. Neither was merged into `main` (`483fa6d`) at the time.

Implemented:

- Rust workspace split into `facturox-core` and `facturox-native`; Iced is already in use. Preserve it rather than repeating UI selection.
- SQLx 0.9 with bundled SQLite, migrations, checked query metadata, WAL/FULL durability and a rebuildable order index. Triggers protect recorded history from accidental edits.
- Event-sourced shop-wide Inventory: products and nonnegative whole-unit quantities. Committed orders are read from history in pages, not held in memory. Stored JSON is strict and separate from domain types. Exactly three commands/events; opening quantity is an atomic event batch. Event positions are not schema versions.
- Drafts are frontend-only and lost on exit. No reservations remain: order commitment immediately deducts quantity. Captured names/prices are checked against current products, then retained as historical facts.
- Stable operation IDs, recorded commands with their event ranges, and exact retries whose receipts are read back from events. Typed results separate "not saved" from "might be saved": the first keeps the draft and unlocks, the second retries once and then locks. Conflicting or unreadable records also lock. Pending frontend requests do not survive restart.
- Company/theme settings, sales-focused catalog, optional opening quantities, inline adjustments and modular native components.
- Adds accent/case-normalized fuzzy name/barcode search and up to five advisory duplicate-product suggestions. Search normalization does not change case-sensitive domain uniqueness.
- CI defines lint, SQLx metadata, dependency checks and unsigned three-platform build/test artifacts; no deployment.

Missing: payment method, returns, durable fiscal intent/backlog, ARCA, invoice rendering/printing, regulated archives, verified off-machine recovery and protected issuer settings. Mutable company settings are not verified fiscal registration.

`docs/catalog-design.md`, `docs/database.md` and `GLOSSARY.md` describe the current implementation. `AGENTS.md` and the brief now match it; the brief's regulatory gates still apply. `docs/electronic-duplicates.md` covers what each sale must be able to archive.

Plans 01–09 are in `done/`; 09 is an agreed design. For the older plans, that is not completion evidence: 06 describes superseded reservations, 07 lacks required cross-platform/recovery evidence, and 08 explicitly leaves settings access control open. Do not infer these gates are satisfied.

## Sequence

| Ticket | Deliverable | Depends on |
|---|---|---|
| [09](../done/09-domain-and-event-model.md) | Domain/event/consistency model (agreed) | Current baseline |
| [10](../done/10-payment-method-checkout.md) | Cash / Card / MP selection through checkout and history (done, PR #22) | 09 |
| [11](../done/11-durable-recovery-and-fiscal-intent.md) | Local restart checks and visible fiscal backlog with fake adapter (done; invoice snapshots and buyer details moved to 13, register receipts to 14) | 10 |
| [12](../done/12-returns-and-corrections.md) | Linked returns and simulated credit notes (done) | 11 |
| [13](13-arca-homologacion.md) | Official-source contract review, WSAA/WSFEv1 homologación | 11; correction cases from 12 before completing returns integration |
| [14](14-production-readiness.md) | Archives, rendering/printing, backups and launch rehearsals | 10–13 |
| [15](15-i18n.md) | Desktop UI in en-US and es-AR | Existing desktop UI; can run in parallel |

[999](999-release-notes.md) lists work deferred until before release. It is not part of this sequence.

The [first archive review](../../../docs/electronic-duplicates.md) is done. Answer its "before ticket 11" questions before fixing what a fiscal record stores; ticket 10 does not depend on them. Free items stay allowed for now; settle how to invoice and archive them in 13/14. Other regulatory work in 13/14 can run alongside local implementation; do not defer discovering a required archival field until after building fiscal payloads. Each ticket has internal checkpoints; ship one tested checkpoint at a time, not the whole backlog in one change.

## Shared constraints

- Pre-production: freely reshape events, requests, projections and the initial SQL migration together. No event-version fields, upcasters, dual readers or compatibility migrations. Regenerate SQLx metadata and fixtures. Reset only explicitly identified disposable development data, with the app stopped; never auto-delete a database.
- Before the first real transactions, freeze the supported persisted contract and establish tested backup/upgrade behavior. Production changes must preserve real records; the current permission to reset is not a permanent operating policy.
- Keep local single-writer SQLite, Iced and UI-neutral services. No server, broker, cloud requirement, generic repository framework or payment-provider integration.
- Do not extract an event-sourcing crate now. Keep transaction/replay/deduplication mechanics private. Reconsider only after two implemented workflows expose the same mechanics; any extraction must retain atomic required projections and leave network side effects outside replay and SQLite transactions.
- Payment method never determines whether a sale requires fiscal handling. It may decide who issues the document: the cash register is expected to issue Cash, and this app Card and MP (ticket 11, decision 3). Cash sales stay visibly unresolved until there is proof. MP means Mercado Pago as a selected method. Payment confirmation, processing and refund tracking are out of scope.
- Total-outage delayed invoicing remains an acknowledged compliance gap; no CAEA or invented offline authorization. Official legal/technical sources must be dated and rechecked; existing brief references are a baseline, not newly verified research.

## Validation observed

On 2026-12-01, formatting, Clippy and `SQLX_OFFLINE=true cargo test --workspace --locked` passed on Linux with rustc 1.102.0-nightly (2026-11-29), the compiler in the pinned `nightly-2026-11-30`: core 24 passed / 1 ignored subprocess helper, native 31 passed. The helper is exercised by the passing crash-recovery parent test. This does not establish GUI, other-platform, hardware, power-loss, disk-full, backup/restore or fiscal readiness. No new CI or homologación run was performed.
