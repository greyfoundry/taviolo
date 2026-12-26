# Runtime source

Infrastructure integration and application coordination around the pure core. Keep persistence, execution, HTTP, configuration, credentials and external adapters explicitly owned.

Only [persistence ownership](persistence/README.md) is implemented: `StateAuthority` and `OwnershipError`. Other module directories remain ownership placeholders. No database, executor, configuration/authentication subsystem or server is implemented.
