---
title: API reference strategy
description: Where future OpenAPI and rustdoc inputs belong and when authoritative generated references will be enabled.
---

Browser session routes are implemented through the runtime's `BrowserAuth` mapping and exercised over the native `BrowserServer` TLS listener. Server CLI/configuration and a complete hosted endpoint contract remain separate work. Core/API crates have locally generated rustdoc, but no hosted package reference. This page defines the reference integration boundary.

## OpenAPI and Scalar

Versioned wire DTOs/schema belong to `crates/taviolo-api/`. Runtime routing and transport mapping belong to `crates/taviolo-runtime/src/http/`. Reviewed generated artifacts belong to `contracts/openapi/`.

The current `v1-components.json` snapshot contains draft `Capabilities`, `Problem`, `SessionStatus` and strict `SessionLogin` schemas. It has no routes or stability guarantee. Generate and check it from the repository root after fetching locked dependencies:

```sh
cargo run -p taviolo-api --example schema --locked --offline > contracts/openapi/v1-components.json
cargo test -p taviolo-api --test wire --locked --offline
```

Tests compare deterministic generated output to the reviewed snapshot and check required fields, wire names and integer bounds. Deserialisation checks representation, not runtime request authority or HTTP semantics.

When complete real artifacts exist, validate them against actual routes and compatibility fixtures before integrating Scalar. Render the reviewed artifact rather than maintaining a separate hand-written endpoint catalogue.

Enable a renderer only when its inputs, supported API version, source revision, asset policy and release-specific path are real. Do not install an empty Scalar viewer now.

## Intended contract conventions

- Opaque resource identities, explicit units and exact large counters.
- Scoped/revocable authority and object-level checks.
- Durable intent before accepting long-running work, with a queryable operation identity.
- Principal/operation-scoped idempotency and conflicting-request detection.
- Conditional edits and immutable configuration/profile revisions.
- Distinct new/existing, partial, accepted and outcome-unknown results.
- Scoped SSE cursors, bounded replay and explicit snapshot resynchronisation.
- Structured verification evidence and member-level receipts.

These conventions are design direction, not published client-compatibility guarantees. Events are not durable job authority.

## Rust documentation

Generate rustdoc from implemented crates with the locked toolchain and dependency graph. Link package/module references to the corresponding source revision.

Check documentation examples with the real crate tests. Do not infer a public API by parsing Rust source with a custom documentation parser.

## Publication gate

Generated references need actual source/artifacts, validation, provenance, version-specific URLs and a tested embedding/build path. Until then, the useful public reference is the [architecture](/taviolo/architecture) and [current status](/taviolo/status).
