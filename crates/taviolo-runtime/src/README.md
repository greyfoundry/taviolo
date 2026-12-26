# Runtime source

Infrastructure integration and application coordination around the pure core. Keep persistence, execution, HTTP, configuration, credentials and external adapters explicitly owned.

[Persistence](persistence/README.md) implements `StateAuthority`, `OwnershipError` and the bounded `prepare_database` operation with `DatabaseReport`/`DatabaseError`. The private owner controller retains authority through explicit SQLx shutdown, including fail-closed error handling. One embedded identity migration establishes the initial database format.

[Configuration](configuration/README.md) implements strict, bounded bootstrap JSON validation with private settings, read-only accessors and redacted diagnostics. Parsing has no filesystem/database/network effects and does not load files or enforce runtime limits.

Other module directories remain ownership placeholders. No live database session/repository, executor, complete configuration/authentication subsystem or server is implemented.
