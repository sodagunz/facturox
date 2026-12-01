# 999 — Before release

Status: deferred. The project is pre-alpha, so none of this blocks current work. Finish it before the shop pilot or any real data. [Ticket 14](14-production-readiness.md) covers the wider production gates.

## Separate development and release databases

Debug and release builds both open `facturox/db.sqlite` in the platform data directory (`Backend::open_default`). A development build run on the shop computer would open real sales data, and a development reset could delete it.

- Give debug builds their own folder, such as `facturox-dev`. Release builds keep `facturox`.
- Test that the two builds resolve to different paths.
- Update the paths in `docs/database.md` and the reset instructions.

## Do not replace a missing database with an empty one

`database::open` always creates a missing file. After a bad restore or a mistyped path, the shop could start a second sales history without noticing.

- Only explicit first-time setup may create a database. Normal startup and maintenance must fail if the file is missing and point to recovery steps.
- Consider a stored shop/database ID to help detect the wrong file.
- Do this together with the separate paths: both change how the app finds and opens its database.

## Stop editing applied migrations

The [pre-alpha rule](../../../docs/database.md#application-database) ends before the first real data.

- Freeze the initial migration. Every later schema change gets a new migration that keeps existing records. Test upgrades on copies of older databases.
- Decide how recorded events and commands will be upgraded. Their JSON format is strict and has no versions.
- Remove reset instructions from anything an operator uses.
- Improve the incompatible-database message: say that nothing was deleted and point to the recovery steps. "The database belongs to another app version" does not tell the operator what to do.

## Durability on macOS

`synchronous=FULL` does not enable SQLite's separate `fullfsync` setting, so a power cut could lose a saved sale. Before release on macOS, enable it, check the active setting and measure the cost. Consider `checkpoint_fullfsync` too.
