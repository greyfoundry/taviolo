---
title: Development status
description: A factual separation of implemented repository capabilities, planned application behaviour and unverified support.
---

Taviolo is in **foundation development**. There is no released content application, installer or supported deployment package.

## Implemented

- Public monorepo with documented ownership boundaries.
- Repeatable repository checks, lint and tests.
- GitHub Actions validation, workflow-security auditing, dependency review and CodeQL for actual JavaScript/Actions sources.
- Dependency update configuration and vulnerability reporting guidance.
- This independent Astro/Starlight documentation application, with local static search and light/dark navigation.
- A dependency-free Rust core library with scoped-grant matching and parallelism-ceiling validation, plus integration tests and rustdoc examples.
- Independent draft capability/problem response DTOs and a deterministic OpenAPI 3.1 component snapshot, without endpoints.
- A runtime state-directory ownership guard for cooperating processes in a trusted, stable local directory, with cross-process tests and compile-fail lifetime/Clone examples.

The [contributor guide](../developers/contributing/) lists the real commands. The ownership suite exercises filesystem coordination only; repository and documentation tests do not establish runtime or platform support. The Windows file-symlink fixture requires a separate explicit CI invocation, not just a passing default suite.

## Design direction, not working features

The Rust modular monolith, native/managed/external providers, durable execution, SQLite ownership, library management, self-hosted delivery and device synchronisation are architectural direction.

Beyond those core rules, draft DTOs and filesystem ownership, reserved Rust/client directories contain ownership READMEs, not implementations. The rules assume trusted inputs and are not a complete authentication, authorisation or profile subsystem. The guard does not certify permissions, network filesystems or database durability. No downloader, managed component manager, database kernel, public endpoint or integration is advertised as working.

## Still evidence-gated

- Desktop framework choice and actual accessibility on supported platforms.
- Exact engine/runtime packaging, licences, provenance and update/rollback behaviour.
- Clean-machine and complete offline installation.
- Native BitTorrent versus managed or external transfer providers.
- Process/network containment, crash recovery, storage durability and physical-device offline behaviour.
- Original-code licensing and contribution/distribution terms.

There is no supported-platform or integration-compatibility matrix yet. A successful documentation build does not establish one.

## Architecture-complete is not feature-complete

**Specified** means ownership and guarantees have been described. **Implemented** means executable behaviour exists. **Verified** means named checks actually passed for a stated scope.

A feature is complete only when its advertised behaviour is implemented and verified. An ADR, dependency name or compiling skeleton does not make that true.

## Documentation stream

Only `main` development documentation exists. There are no archived release versions or stable API references to select. See [versions and compatibility](../documentation/versioning/).

The source is [greyfoundry/taviolo](https://github.com/greyfoundry/taviolo). Deployed builds include their source revision in page metadata; edit links target the current development source.
