# Argentina Grocery POS

Early development: not ready for real checkout or invoicing.

Install [devenv](https://devenv.sh/) and enter `devenv shell`. The shell supplies the pinned Rust nightly, rustfmt and Clippy.

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p facturox-native
cargo deny --locked check advisories licenses sources
```

The native application opens one local backend and stores SQLite in the platform data directory under `facturox/db.sqlite`, or `facturox-dev/db.sqlite` for debug builds. Keep it on a local filesystem. A verified encrypted off-machine backup and restore procedure is required before production.

One Inventory aggregate owns products and quantities and decides orders; recorded orders are read in pages. Create products with unique trimmed names, optional unique barcodes, integer-centavo prices and optional opening quantities. Adjust quantities with signed whole-unit deltas and optional reasons. Draft adds and discard are purely local; **unfinished drafts are lost on exit**. Choose Cash, Card or MP for each order (F6, F7 or F8 on the Catalog screen); there is no default, and the choice is not proof of payment. Free items are allowed if the order total is above zero. Checkout immediately records a closed local order and deducts quantities atomically, or rejects the whole command. Captured first-add prices are validated, not silently repriced.

Manage inventory supports local name/barcode search, ignoring case and accents. When creating a product, the form suggests up to five similar existing products to help spot duplicates. Suggestions are advisory; exact name and barcode uniqueness is still enforced when saving.

If a save definitely did not happen, the app says so, keeps the draft and unlocks. An unknown result is retried once internally with the identical request. If it remains unknown, or the operation is already recorded but conflicting or unreadable, the app shows an error and locks changes rather than risking a duplicate operation. Order history shows the local time, total, payment method and items of each sale, and older orders can still be loaded while locked. There are no manual refresh or retry controls. After restart, inspect history before re-entering an uncertain operation: pending frontend requests are not recovered across process exit. Commands are validated against current Inventory; callers do not supply revisions. Successful writes update the affected frontend state from committed events, without reloading everything.

Every committed order, whatever its payment method, saves one fiscal intent in the same transaction. Card and MP requests start automatically. Cash waits, because a separate cash register is expected to issue and report it. If the register is down, use "Request invoice" in the order history and confirm that it issued no receipt. The Catalog screen counts unresolved sales, including cash sales with no confirmed receipt. **Only debug builds can make requests, and only to a fake ARCA**: choose a result in the red panel. No result is a real invoice, and release builds cannot send any. Closed orders are **pending fiscal handling**, not payment records or authorized invoices. No ARCA integration is included. The regulatory release gates and the acknowledged total-outage compliance gap in `project-brief.md` still apply.

**Pre-alpha database:** there is no real data yet, so we edit the initial migration instead of adding new ones. After each edit, existing databases fail to open with "was previously applied but has been modified" and must be reset. The app never deletes a database itself. Debug builds use `facturox-dev/db.sqlite` (`facturox-dev\data\db.sqlite` on Windows), separate from release builds. This approach must end before any real data: see the [release notes](.agents/plans/backlog/999-release-notes.md).

See [database development](docs/database.md) for reset precautions, recovery limitations and SQLx metadata preparation. See [Inventory design](docs/catalog-design.md) for boundaries and price/retry policies.

CI builds unsigned artifacts on Linux x86-64, Windows x86-64 and macOS ARM64. Compilation does not verify graphics or hardware; exercise the application on each platform before release. CI builds and checks only; it does not deploy a service.
