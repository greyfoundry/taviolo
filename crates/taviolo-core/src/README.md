# Core source

Framework-independent Rust modules. Domain modules own their rules and capability interfaces; runtime implementations remain outside this package.

`lib.rs` exposes the initial `security` grant matcher, `policy` parallelism validator and bounded exact-revision parallelism/discovery profile resolvers, durable job-attempt rules and fixed-size subscription cycle-budget policy and bounded anchored interval planning. They use only the standard library. Other reserved modules are not compiled implementations.

The discovery family shares ancestry validation with parallelism and explains typed field precedence against fresh operator bounds. It performs no persistence, recurring-interest/candidate selection, source IO or effect authorization.
