---
title: Architecture
description: Taviolo's intended modular boundaries, capability providers, data ownership and durable execution guarantees.
---

Taviolo's intended architecture is **one authoritative Rust modular monolith**, with independently replaceable clients. The application is not implemented yet; this page states the boundaries implementation must preserve.

The [runtime and worker coordination ADR](/taviolo/decisions/runtime-and-coordination) records the current Rust production choice, resource ownership and conditions for reconsidering a BEAM component.

The [acquisition input storage ADR](/taviolo/decisions/acquisition-input-storage) records the implemented admission component's scoped encrypted inputs, single-writer transactions and key recovery boundary. Acquisition execution remains subsequent work.

The [native content ADR](/taviolo/decisions/native-verified-content) records supplied-byte storage, borrowed physical ownership, publication without overwriting and verified prepared-result recovery. Production HTTP acquisition transport remains subsequent work.

## Four responsibility seams

- **`taviolo-core`:** framework-independent domain types, invariants, authority, policy and application operations.
- **`taviolo-api`:** versioned wire DTOs and schema, independent of domain, database and runtime types.
- **`taviolo-runtime`:** persistence, execution, configuration/authentication, HTTP mapping and external adapters.
- **`taviolo`:** thin executable composition and CLI/server startup.

These are ownership seams, not a request for a crate per capability. Internal calls remain direct and typed; no HTTP or broker is needed between modules in the same process.

Remote clients consume the public protocol, never the server database. An embedded desktop shell may invoke the same scoped application interface in-process without a separately administered server.

## Capabilities before engines

An operation describes what is needed. Providers advertise what they can actually do, including resume granularity, cancellation, progress, authentication, streaming, seeding, verification and resource requirements.

Native, managed and external implementations can coexist. Execution location is separate: a remote executor may itself run native code or a managed tool.

Selection considers capability/version compatibility, platform, policy, permissions, locality, available resources and explicit user preferences. Record the selected provider, version and location with an attempt.

**Do not silently change the provider of active work.** Safe fallback before dispatch and an explicit reconciled restart are different operations.

## Runtime adapter ownership

Adapters are grouped into sources, engines, controllers, destinations and storage transports. A connector can implement several capabilities without being duplicated.

Adapters normalise external observations and receipts. Scheduling, permissions, retention and durable application semantics remain outside them.

Managed components need trusted verified artifacts, version pinning, health checks, atomic activation and rollback. External tools remain externally owned unless the user explicitly chooses otherwise.

## Identities and custody

Keep these concepts separate:

1. A logical item and its source identity/provenance.
2. An asset representation and the physical locations holding its bytes.
3. A durable job intent and its individual attempts.
4. Remote handles, delivery receipts and verification evidence.
5. Desired device manifests and device-confirmed local inventory.

One item can have multiple representations and destinations. A gallery or torrent can contain many assets. Remote completion does not prove the bytes are locally accessible.

## Durable execution

- Commit durable intent before dispatching external effects.
- Fence stale attempt observations; lease expiry is not proof an external effect stopped.
- Reconcile an unknown remote outcome before retrying work that may already have been accepted.
- Distinguish import acceptance, destination-object observation and verified byte equality.
- Count subscription admission in logical items; retries and restarts do not refill a cycle's budget.

The initial persistence direction is application-owned SQLite on local storage, with bounded transactions and explicitly verified connection/durability settings. Runtime correctness still needs implementation and fault tests.

## Storage and safe removal

Staging, the canonical library and exports/destinations have distinct roles. Preserve originals and provenance where configured; derived formats are not archival originals.

Retention must arbitrate active work, seeding, delivery, pins and device commitments against deletion authority. Never delete externally owned files merely because a referenced job completed.

Backup/restore establishes a new authority incarnation and reconciles surviving external work. A database token alone cannot stop an already-running subprocess or remote effect.

## Interfaces and security

The intended public boundary uses versioned HTTP/JSON and reviewed OpenAPI, with scoped SSE notifications. Events are not durable job authority.

Profiles configure desired behaviour; current grants, operator ceilings and actual host enforcement determine what is permitted. UI frameworks and advanced settings must not bypass those limits.

See [API reference strategy](/taviolo/documentation/api-references) for future generated references and [development status](/taviolo/status) for what exists today.
