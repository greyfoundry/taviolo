# Core source

Framework-independent Rust modules. Domain modules own their rules and capability interfaces; runtime implementations remain outside this package.

`lib.rs` exposes the initial `security` grant matcher and `policy` parallelism validator. Both use only the standard library. Other reserved modules are not compiled implementations.
