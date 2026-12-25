---
title: API reference strategy
description: Where future OpenAPI and rustdoc inputs belong and when authoritative generated references will be enabled.
---

There are **no implemented API endpoints or complete OpenAPI document yet**. The initial core crate has locally generated rustdoc, but no hosted package reference. This page defines the integration boundary; it is not an endpoint reference.

## OpenAPI and Scalar

Versioned wire DTOs/schema belong to `crates/taviolo-api/`. Runtime routing and transport mapping belong to `crates/taviolo-runtime/src/http/`. Reviewed generated artifacts belong to `contracts/openapi/`.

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

Generated references need actual source/artifacts, validation, provenance, version-specific URLs and a tested embedding/build path. Until then, the useful public reference is the [architecture](../../architecture/) and [current status](../../status/).
