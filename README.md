# Taviolo

A local-first content control plane for discovery, subscriptions, acquisition, preservation, organisation, delivery and verified offline copies.

## Status

This repository contains initial dependency-free Rust core rules, independent draft wire DTOs/schema components, local-state ownership, bounded SQLite preparation and trusted-local authority records, repository CI/security tooling and an Astro/Starlight documentation application. Offline operations return after acknowledged connection closure. The installation-owned store audits current state at startup, serves typed requests on one connection and acknowledges final closure at shutdown.

[Bootstrap configuration](crates/taviolo-runtime/src/configuration/README.md) supports strict JSON validation and bounded loading from explicit operator-controlled files/readers. The [offline commands](crates/taviolo/README.md) separate `check-config` validation from `prepare-state` database preparation. Diagnostics omit supplied paths/values; no automatic discovery, environment merging or execution-limit enforcement is implemented.

`provision-local-scope --config <path> --request-key <key>` atomically creates local principal/library/read-grant records. Same-key retry returns the same IDs without restoring revoked permissions. Runtime also provides fresh exact grant checks and revoke under the existing owner lifecycle; these are trusted-local operations, not authentication or a live service.

Runtime also stores immutable library-scoped parallelism revisions, with exact-target retry and explanations against a current operator ceiling. Offline `revise-local-profile` and `explain-local-profile` consume these trusted-local APIs over prepared database version 10. Inheritance, presets and execution enforcement remain future work. See [profile semantics](crates/taviolo-runtime/src/persistence/README.md#immutable-local-profile-revisions).

An [installation-owned store](crates/taviolo-runtime/src/persistence/README.md#installation-owned-store) retains root ownership and one connection for a running process and provides bounded typed asynchronous clients. It requires current prepared state, acknowledges operation transactions and drains admitted work before acknowledged native closure at shutdown.

[Local password credentials](crates/taviolo-runtime/src/credentials/README.md) bind existing principals, verify through maintained primitives outside the database actor and recheck current credential revisions. Offline commands set/revoke/inspect credentials using bounded piped password input, without placing passwords in arguments or configuration. Explicit preparation upgrades to database version 10 while preserving earlier state/history.

[Native authenticated sessions](crates/taviolo-runtime/src/credentials/README.md#native-authenticated-sessions) provide persisted login/restore/logout, fixed absolute expiry, current credential generation and scoped grant checks through the same owned store. Embedded consumers need no loopback HTTP; network authentication transport remains separate work.

[Durable acquisition admission](crates/taviolo-runtime/src/persistence/acquisitions/README.md) persists scoped HTTP requests and ready intents, with exact replay, queue ceilings and cancellation. Source addresses use protected encrypted material; explicit job grants remain separate from read-only provisioning. Persistent claims reserve slots/maximum bytes and retain uncertain work for reconciliation across expiry/restart. These trusted-local APIs do not start downloads.

[Native verified content](crates/taviolo-runtime/src/content/README.md) stores bytes through bounded, owner-borrowing writers, readback verification and publication without overwriting existing content. Verified assets support current scoped offline reads and verification, physical deduplication and prepared-result recovery after restart. Migration8 preserves existing inputs and leases.

[Native HTTP acquisition](crates/taviolo-runtime/src/sources/http/README.md) streams actual HTTP/HTTPS bytes into that storage through one joined asynchronous worker, bounded reads, explicit destination policy and normal TLS verification. The trusted native API checks the original intent and current lease/grants. [Stopped partial reconciliation](crates/taviolo-runtime/src/content/README.md#stopped-partials-and-explicit-retry) supports explicit fenced retry while preserving and charging old partials. [Explicit cleanup](crates/taviolo-runtime/src/content/README.md#explicit-partial-cleanup) records deletion intent and confirms namespace removal before releasing a retained reservation once. Automatic dispatch, a deployed content service, server CLI/deployment profile and application clients remain future work. See [persistence](crates/taviolo-runtime/src/persistence/README.md) for ownership, fail-closed restart and unverified durability/platform limits.

## Repository map

- [`crates/`](crates/README.md): framework-independent core, versioned API types, runtime integration and thin server/CLI entry points.
- [`clients/`](clients/README.md): independent web, desktop, Android and iOS clients.
- [`contracts/`](contracts/README.md): reviewed OpenAPI artifacts and compatibility fixtures.
- [`tests/`](tests/README.md): cross-module lifecycle/recovery scenarios; package tests remain with their packages.
- [`docs/`](docs/README.md): independently buildable public documentation, scope and architecture.
- [`packaging/`](packaging/README.md): future installers and deployment definitions.

Reserved application directories contain ownership READMEs. The documentation package owns its framework/content directories without rendering placeholder READMEs as pages.

See [contributing](CONTRIBUTING.md) for repository checks and [security](SECURITY.md) for reporting guidance.

## Licence and attribution

Taviolo's original code and documentation are licensed under the [Apache License 2.0](LICENSE), allowing personal and commercial use, modification and redistribution. Keep the applicable copyright/licence notices and the Greyfoundry credit and original repository link in [NOTICE](NOTICE) when redistributing covered copies or derivatives, including renamed or independently maintained forks. Apache's redistribution terms govern how those notices are provided.

Third-party dependencies and assets retain their own licences and attribution requirements.

## Architectural boundaries

- One authoritative Rust modular monolith per installation; no mandatory central relay or cloud account.
- Native-first, self-contained, hybrid-capable: advertised baseline features should not require manual dependency assembly.
- Pure domain policy and authority rules stay in `taviolo-core`.
- Wire types stay independent of domain/persistence internals in `taviolo-api`.
- Runtime adapters implement external interactions; they do not own scheduling, permissions or retention.
- Remote clients use the public API; an embedded shell can use the scoped application interface in-process. Neither uses the server database directly.
- Use the latest stable compatible tools/dependencies, pin tested resolutions and document compatibility exceptions.

No platform-support or integration-compatibility claim is implied by a reserved directory.

[Browser authentication mapping](crates/taviolo-runtime/src/http/README.md) consumes the native session service through discovery/login/status/logout routes, explicit same-origin and secure-cookie policy, bounded admission and body deadlines. `BrowserServer` adds an explicitly configured native TLS listener with bounded owned connections and shutdown. Server CLI/configuration, real-browser qualification and separately scoped device/API access remain separate work.
