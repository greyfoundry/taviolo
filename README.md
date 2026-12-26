# Taviolo

A local-first content control plane for discovery, subscriptions, acquisition, preservation, organisation, delivery and verified offline copies.

## Status

This repository contains initial dependency-free Rust core rules, independent draft wire DTOs/schema components, a trusted-local-state-directory ownership guard, repository CI/security tooling and an Astro/Starlight documentation application. There is no runnable content application, database, endpoint, client or integration yet.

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
