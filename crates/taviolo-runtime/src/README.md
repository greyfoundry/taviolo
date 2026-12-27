# Runtime source

Infrastructure integration and application coordination around the pure core. Keep persistence, execution, HTTP, configuration, credentials and external adapters explicitly owned.

[Persistence](persistence/README.md) implements `StateAuthority`, bounded `prepare_database`, trusted-local scope provisioning/check/revoke and immutable library-scoped parallelism revisions. The single private owner controller retains authority through explicit SQLx shutdown, including fail-closed error handling. Three immutable migrations establish format identity, local principal/library/grant/retry records and profile revision history. Runtime calls core for grant and current-ceiling decisions; no connection/pool escapes.

[Configuration](configuration/README.md) implements strict bootstrap JSON validation and bounded reader/regular-file loading with private settings, read-only accessors and safe diagnostics. `from_json` has no I/O; explicit loading reads only the selected source and does not acquire state, open SQLite, start a listener or enforce runtime limits.

The [native HTTP source](sources/README.md) and [native content adapter](content/README.md) acquire and verify bytes through the existing store authority. See the [runtime overview](../README.md) for current credential, session, hosting and acquisition capabilities and their limitations. Reserved discovery/engine/destination integrations remain ownership placeholders; the complete content platform is not implemented.
