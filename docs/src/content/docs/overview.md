---
title: Vision and scope
description: The intended Taviolo product, its self-contained provider model and the limits of current support.
---

Taviolo is intended to be a **local-first, self-hostable content platform**: acquire, automate, organise, preserve and distribute digital content without surrendering control of your library.

This page describes design direction, not implemented support. See [development status](/taviolo/status) for the current repository.

## A supported installation should be useful

Ordinary users should not have to install Python, downloaders, codecs and transfer clients separately before an advertised default feature works.

A complete offline installer can include its required components. A smaller installer can retrieve optional components with clear download and disk-use disclosure. A capability is not ready until its actual dependencies are installed and healthy.

The guarantee is a **self-contained supported installation experience**, not that every engine can be bundled on every operating system. Exact artifacts, licences, runtimes, signing and platform restrictions need verification before support is advertised.

## Broad content, explicit capabilities

The intended scope includes video, audio, images, galleries, podcasts, books, comics, documents, archives and ordinary files. Transfer and discovery candidates include HTTP, feeds, playlists, channels, torrents, scheduled recordings and selected archival workflows.

Processing, metadata, provenance, retention, self-hosted delivery and offline device copies belong to the same product vision. Existing local content and supported local operations should remain useful without internet access.

This does **not** mean universal website support, every protocol on every platform or access to protected content. No DRM or access-control circumvention is part of the design.

## Providers can work together

- **Native:** suitable built-in Rust implementations.
- **Managed:** approved bundled or application-managed engines and isolated runtimes.
- **External:** explicitly configured binaries, clients or services.

For example, a future installation could use native HTTP, managed extraction and an existing remote torrent client. That is an architectural example, not a working configuration.

Provider kind, execution location, supported lifecycle operations and byte custody are separate concerns. Choosing an external service does not mean Taviolo owns its files.

## One application, not an infrastructure project

The initial model is one authoritative Rust modular monolith and one state store. No required cloud account, central byte relay, Redis, message broker or Kubernetes.

Desktop, headless, browser, CLI and eventual mobile interfaces should share application semantics, not duplicate the scheduler or permission system. Remote clients use a public protocol; an embedded desktop shell can use the same scoped application boundary in-process.

Read [architecture](/taviolo/architecture) for module ownership and recovery principles.
