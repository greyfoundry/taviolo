# Rust packages

Package boundaries: `taviolo-core`, `taviolo-api`, `taviolo-runtime` and thin `taviolo` composition.

`taviolo-core` is dependency-free scoped-grant/profile-ceiling rules. `taviolo-api` independently owns draft response DTOs/components. `taviolo-runtime` implements ownership, SQLite preparation, trusted-local scope/grant transactions, immutable library-scoped parallelism revisions using core and strict bootstrap validation/loading, without a live store/pool. Thin `taviolo` composes explicit offline validation/preparation/provisioning through runtime only. Profile CLI consumers remain future work. Other modules remain ownership placeholders. Add packages only with tested functionality; not a crate per engine, table or domain module.
