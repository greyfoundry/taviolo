# Rust packages

Package boundaries: `taviolo-core`, `taviolo-api`, `taviolo-runtime` and thin `taviolo` composition.

`taviolo-core` is dependency-free scoped-grant/profile-ceiling rules. `taviolo-api` independently owns draft response DTOs/components. `taviolo-runtime` implements ownership, bounded SQLite preparation and strict bootstrap validation/loading with safe diagnostics, without a live store/pool. Thin `taviolo` composes explicit offline `check-config`/`prepare-state` commands through runtime only. Other modules remain ownership placeholders. Add packages only with tested functionality; not a crate per engine, table or domain module.
