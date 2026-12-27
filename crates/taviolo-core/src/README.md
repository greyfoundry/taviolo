# Core source

Framework-independent Rust modules. Domain modules own their rules and capability interfaces; runtime implementations remain outside this package.

`lib.rs` exposes the initial `security` grant matcher, `policy` parallelism validator and bounded exact-revision parallelism profile resolver, plus the durable job-attempt rules. They use only the standard library. Other reserved modules are not compiled implementations.
