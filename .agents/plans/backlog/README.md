# Next delivery plans

Drafts for review, 2026-11-05. No feature implementation or production approval is implied.

## Current branch baseline

Inspected `feat-fzf-products` at `f8fc320`; its local remote-tracking ref has the same head (no fetch performed). It is one commit beyond local `main` (`483fa6d`). Existing uncommitted moves of plans 06–08 into `done/` were left untouched.

Implemented, including changes not reflected in the original planning:

- Rust workspace split into `facturox-core` and `facturox-native`; Iced is already in use. Preserve it rather than repeating UI selection.
- SQLx 0.9 with bundled SQLite, migrations, checked query metadata, WAL/FULL durability and transactional read models.
- Event-sourced shop-wide Inventory: products, nonnegative whole-unit quantities and committed orders. Exactly three commands/events; opening quantity is an atomic event batch. Event positions are not schema versions.
- Drafts are frontend-only and lost on exit. No reservations remain: order commitment immediately deducts quantity. Captured names/prices are checked against current products, then retained as historical facts.
- Stable operation IDs, persisted successful requests/receipts and exact retries; uncertain frontend results retry once, then lock editing. Pending frontend requests do not survive restart.
- Company/theme settings, sales-focused catalog, optional opening quantities, inline adjustments and modular native components.
- This branch adds accent/case-normalized fuzzy name/barcode search and up to five advisory duplicate-product suggestions. Search normalization does not change case-sensitive domain uniqueness.
- CI defines lint, SQLx metadata, dependency checks and unsigned three-platform build/test artifacts; no deployment.

Missing: payment method, returns, durable fiscal intent/backlog, ARCA, invoice rendering/printing, regulated archives, verified off-machine recovery and protected issuer settings. Mutable company settings are not verified fiscal registration.

`docs/catalog-design.md`, `docs/database.md` and `GLOSSARY.md` describe the current implementation better than the original brief. The brief's pre-implementation/UI-undecided/no-event-sourcing wording is historical; its regulatory gates still apply. Ticket 09 reconciles that drift after review, without rewriting historical plans as though their reservation model still existed.

Plans 01–05 remain under `backlog/` despite implemented work. Placement of 06–08 under `done/` is not completion evidence: 06 describes superseded reservations, 07 lacks required cross-platform/recovery evidence, and 08 explicitly leaves settings access control open. Do not infer these gates are satisfied.

## Sequence

| Ticket | Deliverable | Depends on |
|---|---|---|
| [09](09-domain-and-event-model.md) | Reviewed domain/event/consistency model | Current baseline |
| [10](10-payment-method-checkout.md) | Cash / Card / MP selection through checkout and history | 09 |
| [11](11-durable-recovery-and-fiscal-intent.md) | Local restart checks and visible fiscal backlog with fake adapter | 10 |
| [12](12-returns-and-corrections.md) | Linked returns and fiscal correction intent | 11 |
| [13](13-arca-homologacion.md) | Official-source contract review, WSAA/WSFEv1 homologación | 11; correction cases from 12 before completing returns integration |
| [14](14-production-readiness.md) | Archives, rendering/printing, backups and launch rehearsals | 10–13 |

Regulatory/archive discovery in 13/14 can run alongside local implementation once 09 is agreed; do not defer discovering a required archival field until after building fiscal payloads. Each ticket has internal checkpoints; ship one tested checkpoint at a time, not all six in one change.

## Shared constraints

- Pre-production: freely reshape events, requests, projections and the initial SQL migration together. No event-version fields, upcasters, dual readers or compatibility migrations. Regenerate SQLx metadata and fixtures. Reset only explicitly identified disposable development data, with the app stopped; never auto-delete a database. No database was reset during this planning pass.
- Before the first real transactions, freeze the supported persisted contract and establish tested backup/upgrade behavior. Production changes must preserve real records; the current permission to reset is not a permanent operating policy.
- Keep local single-writer SQLite, Iced and UI-neutral services. No server, broker, cloud requirement, generic repository framework or payment-provider integration.
- Do not extract an event-sourcing crate now. Keep transaction/replay/deduplication mechanics private. Reconsider only after two implemented workflows expose the same mechanics; any extraction must retain atomic required projections and leave network side effects outside replay and SQLite transactions.
- Payment method never determines whether a sale requires fiscal handling. MP means Mercado Pago as a selected method. Payment confirmation, processing and refund tracking are out of scope.
- Total-outage delayed invoicing remains an acknowledged compliance gap; no CAEA or invented offline authorization. Official legal/technical sources must be dated and rechecked; existing brief references are a baseline, not newly verified research.

## Validation observed

`SQLX_OFFLINE=true cargo test --workspace --locked` passed on Linux during this inspection: core 14 passed / 1 ignored subprocess helper, native 28 passed. The helper is exercised by the passing crash-recovery parent test. This does not establish GUI, other-platform, hardware, power-loss, disk-full, backup/restore or fiscal readiness. No new CI or homologación run was performed.
