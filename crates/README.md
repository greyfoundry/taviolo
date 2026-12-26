# Rust packages

Package boundaries: `taviolo-core`, `taviolo-api`, `taviolo-runtime` and thin `taviolo` composition.

`taviolo-core` is a dependency-free library implementing initial scoped-grant and profile-ceiling rules. `taviolo-api` independently owns draft response DTOs and their generated components. `taviolo-runtime` implements cooperating-process ownership and bounded SQLite preparation with native/connection-policy checks and one identity migration; it exposes no live store/pool. Other runtime modules and thin composition remain ownership placeholders. Add packages only with tested functionality; do not create a crate per engine, table or domain module.
