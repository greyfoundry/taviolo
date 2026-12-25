# Public API

Reserved for implemented operation documentation, authentication/client guides and compatibility policy.

Versioned wire types belong to `crates/taviolo-api/`; runtime HTTP routing/mapping belongs to `crates/taviolo-runtime/src/http/`. Generated schema artifacts belong to `contracts/openapi/`.

No stable API or complete OpenAPI artifact is implemented yet.

## Intended contract conventions

- Versioned HTTP/JSON and reviewed OpenAPI; independent API, application, database, profile and adapter versions.
- Opaque resource identities, explicit units, exact large counters and bounded cursor pagination.
- Scoped/revocable access, object-level authorisation and capability discovery.
- Long-running acceptance only after durable intent commits, with a queryable Taviolo operation identity.
- Principal/operation-scoped idempotency keys with request-fingerprint conflict detection.
- Separate remote acceptance, new/existing results, partial success and unknown outcomes.
- Conditional edits and immutable configuration/profile revisions.
- SSE notifications with scoped cursors, bounded replay and explicit snapshot resynchronisation; events are not durable job authority.
- Structured verification evidence and member-level receipts rather than an unqualified success flag.

These are architectural conventions, not implemented endpoints or a published client-compatibility guarantee.
