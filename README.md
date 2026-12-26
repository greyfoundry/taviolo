# Taviolo

A local-first content control plane for discovery, subscriptions, acquisition, preservation, organisation, delivery and verified offline copies.

## Status

This repository contains initial dependency-free Rust core rules, independent draft wire DTOs/schema components, trusted-local-state ownership and bounded SQLite preparation, repository CI/security tooling and an Astro/Starlight documentation application. Preparation audits the bundled native runtime and connection policy, applies one format-identity migration and returns only after acknowledged connection closure.

[Bootstrap configuration](crates/taviolo-runtime/src/configuration/README.md) supports strict JSON validation and bounded loading from explicit operator-controlled files/readers. The [offline commands](crates/taviolo/README.md) separate `check-config` validation from `prepare-state` database preparation. Diagnostics omit supplied paths/values; no automatic discovery, environment merging or execution-limit enforcement is implemented.

There is no content service, live store/pool, durable execution kernel, endpoint, client or integration yet. See [persistence](crates/taviolo-runtime/src/persistence/README.md) for the implemented scope, fail-closed restart requirement and unverified durability/platform limits.

## Repository map

- [`crates/`](crates/README.md): framework-independent core, versioned API types, runtime integration and thin server/CLI entry points.
- [`clients/`](clients/README.md): independent web, desktop, Android and iOS clients.
- [`contracts/`](contracts/README.md): reviewed OpenAPI artifacts and compatibility fixtures.
- [`tests/`](tests/README.md): cross-module lifecycle/recovery scenarios; package tests remain with their packages.
- [`docs/`](docs/README.md): independently buildable public documentation, scope and architecture.
- [`packaging/`](packaging/README.md): future installers and deployment definitions.

Reserved application directories contain ownership READMEs. The documentation package owns its framework/content directories without rendering placeholder READMEs as pages.

See [contributing](CONTRIBUTING.md) for repository checks and [security](SECURITY.md) for reporting guidance.

## Architectural boundaries

- One authoritative Rust modular monolith per installation; no mandatory central relay or cloud account.
- Native-first, self-contained, hybrid-capable: advertised baseline features should not require manual dependency assembly.
- Pure domain policy and authority rules stay in `taviolo-core`.
- Wire types stay independent of domain/persistence internals in `taviolo-api`.
- Runtime adapters implement external interactions; they do not own scheduling, permissions or retention.
- Remote clients use the public API; an embedded shell can use the scoped application interface in-process. Neither uses the server database directly.
- Use the latest stable compatible tools/dependencies, pin tested resolutions and document compatibility exceptions.

No platform-support or integration-compatibility claim is implied by a reserved directory.
