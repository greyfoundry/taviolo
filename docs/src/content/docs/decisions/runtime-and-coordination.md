---
title: "ADR: Runtime and worker coordination"
description: Why Taviolo keeps Rust as its production runtime, how worker resources and durable state are owned, and when a BEAM component would be reconsidered.
---

**Status:** Accepted current direction. **Date:** 26 December 2026.

Keep Rust as Taviolo's production runtime and authoritative backend. Use bounded asynchronous work and explicitly supervised native processes where the workload requires them. Elixir, Erlang/OTP and Gleam remain candidates for a later, narrowly owned component; they are not production dependencies.

This decision sets implementation boundaries. It does not certify subscription capacity, engine isolation, packaging support or completion of the acquisition platform. See [development status](/taviolo/status) for implemented features.

## Context and requirements

Taviolo needs a useful standalone desktop installation and headless operation without a mandatory second service or manually assembled language runtimes. It must preserve one domain and persistence authority while handling slow sources, native engines, failures and workloads with very different resource costs.

Subscription count does not determine concurrent execution. A coordinator can multiplex many I/O requests; one native process can require several CPU permits. Scheduling pressure, transfer throughput, CPU processing and storage contention need separate measurements.

The current repository already has Rust domain/API boundaries, an installation-owned SQLite store and native authentication foundations. The [store connection lifecycle fix](https://github.com/greyfoundry/taviolo/pull/29) addresses repeated database admission checks in Rust. The [TLS hosting foundation](https://github.com/greyfoundry/taviolo/pull/30) keeps network connections owned and bounded. These changes do not implement the content platform.

## Evidence and its limits

**Upstream facts:** [Tokio task collections](https://docs.rs/tokio/latest/tokio/task/struct.JoinSet.html) provide task lifecycle operations. [OTP supervisors](https://elixir.hexdocs.pm/1.20.5/Supervisor.html) provide structured child startup, shutdown and restart. Neither establishes Taviolo's durable job outcomes across a process crash or remote side effect. Those require application state, fencing and reconciliation.

**Exploratory results:** paired HTTP and durable-state/process-protocol fixtures exercised Rust and Elixir coordination of the same Rust-owned kernel. Separate Rust fixtures exercised native worker lifecycle and resource accounting. These established working interoperability and useful failure contracts. They have not demonstrated an operational benefit sufficient to justify a second production runtime.

The scheduler diagnostic used equivalent persistence but serviced a bounded prefix of larger synthetic queues. Native CPU probes used controlled helpers rather than acquisition engines. Partial queue service, artificial counter work and host-dependent observation overhead cannot establish a universal language ranking or supported subscription capacity. Fairness, adaptive scaling, endurance and real-engine resource enforcement remain verification work.

**Architectural judgement:** retaining the existing Rust authority currently has the clearest maintenance and packaging cost. This judgement can change when a concrete workload demonstrates a material benefit from OTP. The decision does not assume that Rust is faster or that OTP supervision has no value.

Primary documentation was reviewed on 26 December 2026. The linked Tokio page described version 1.55.0 when reviewed; Elixir and Mix references are versioned below.

## Alternatives

| Architecture | Ownership and consequence | Disposition |
| --- | --- | --- |
| Rust only | Rust owns domain commands, persistence, scheduling semantics and execution supervision. One runtime serves desktop and headless installations. | Selected baseline. |
| Rust with Elixir orchestration | Rust keeps authoritative operations; OTP supervises a clearly bounded activity through typed process communication. Adds runtime, protocol and packaging responsibilities. | Reconsider for demonstrated operational benefit. |
| Elixir application coordinator with Rust execution | Moves scheduling authority and requires a deliberate migration of state ownership and recovery semantics. | Not justified by current evidence. |
| Optional BEAM server deployment | Can preserve a Rust desktop path, but must reuse the same authoritative operations and job semantics. Two independent schedulers would create divergent behavior. | Possible later deployment option; no current implementation commitment. |

Gleam adds no currently required component. A future typed BEAM component can be evaluated on its own merits. Phoenix, LiveView, Oban and other ecosystem choices follow an actual ownership or interface need; they do not justify creating one.

## Ownership and worker admission

Rust remains authoritative for subscriptions, discovery cursors, jobs, leases, provider configuration, content/assets, storage references, deliveries, device manifests and retention policies as those features are implemented. Other runtimes must use explicit application commands rather than independently writing the same database state.

Execution admission must account for CPU permits, connection permits, process slots, memory and temporary storage together. Physical process lifetime and active stage lifetime can require separate reservations. A completed stage can release its CPU allocation while a persistent context continues holding its process slot.

Cancellation, lease expiry, disconnected callers and stale results do not prove physical work stopped. Retain the affected capacity until a matching owned task/process handle or other reviewed mechanism establishes stop. Startup reconciliation must account for surviving or uncertain work before admitting replacements. A supervisor restart cannot manufacture a successful download or delivery receipt.

Scaling decisions should use eligible service work, queue age, observed productive capacity, resource headroom and startup cost. Future retries, source cooldowns, blocked dependencies and unavailable storage are not runnable demand. Apply hard bounds, fairness, hysteresis and safe drain behavior before increasing concurrency. A permanent process or timer per subscription is not the default model.

## Interoperability and security

A later BEAM component should start with a versioned, bounded process/application interface and one explicit state owner. Owned local pipes are a privileged composition boundary; loopback HTTP alone does not authenticate a caller. Remote workers need separate authentication, authorization and fencing. Erlang distribution is not exposed by default.

Do not use NIFs for untrusted media processing to reduce invocation overhead. [Erlang's NIF documentation](https://www.erlang.org/doc/system/nif.html) explicitly places native code in the emulator's failure domain: a native crash can terminate the whole VM. Dirty schedulers do not provide an OS process boundary.

Supervised subprocesses can contain a native crash, but they are not automatically a sandbox. Filesystem/network permissions, descendants, secrets, updates and platform resource enforcement require their own design and tests. Memory/CPU estimates are admission inputs rather than a claim that an operating-system quota is enforced.

## Packaging, maintenance and rollback

Rust remains the only production language/runtime requirement. Development experiments do not add BEAM to desktop installers or require users to manage another service.

[Mix releases can bundle ERTS](https://mix.hexdocs.pm/1.20.5/Mix.Tasks.Release.html), so self-contained BEAM distribution is technically possible. Adoption would still require compatible target builds, native-library qualification, signing, updates, startup/shutdown behavior and installer-size assessment. Passing development tests on one host does not qualify all desktop or NAS environments.

Rust requires explicit supervision and observability code that OTP might simplify. Conversely, a second runtime introduces another lifecycle, protocol, toolchain and dependency surface. Current evidence supports retaining Rust while keeping those trade-offs visible.

This decision requires no database migration. Experiments remain isolated from production. Any later adoption must specify rollback before integration: stop new admission, drain or reconcile owned work, retain uncertain outcomes, and preserve authoritative state. Remote effects do not acquire exactly-once semantics through a runtime switch.

## Reconsideration triggers

Reopen this decision when all of the following are available:

- A concrete need, such as persistent device connections or remote execution coordination, whose maintenance or operational cost is materially improved by OTP.
- Reproducible comparisons with equivalent persistence, retries, resource limits and successful-work definitions, including failures and recovery rather than HTTP requests alone.
- Repeated latency, CPU/memory, queue/fairness and recovery observations with disclosed methodology and overhead.
- One clear domain/database owner, a bounded integration interface, a useful standalone desktop path and tested packaging/rollback for the intended targets.

Thousands of subscriptions, benchmark headlines or a high lightweight-process count alone do not satisfy these conditions.
