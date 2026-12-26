# Rust packages

Package boundaries: `taviolo-core`, `taviolo-api`, `taviolo-runtime` and thin `taviolo` composition.

`taviolo-core` is a dependency-free library implementing initial scoped-grant and profile-ceiling rules. `taviolo-api` independently owns draft response DTOs and their generated components. Runtime/composition directories remain ownership placeholders without manifests. Add packages only with tested functionality; do not create a crate per engine, table or domain module.
