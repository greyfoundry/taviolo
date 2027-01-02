# Taviolo core

Owns domain types, invariants, application operations, pure policy/authority decisions and narrow effect ports.

The first implementation is a dependency-free library:

- `security`: matches one principal/library/action grant and an operator decision, denying otherwise.
- `policy`: selects an explicit or inherited parallelism value and rejects zero or above-ceiling values without clamping.
- `policy::profiles`: resolves bounded single-parent ancestry using exact immutable revisions, explains scalar precedence and rejects cycles, missing/duplicate revisions and excess depth before applying the current ceiling.
- `policy::discovery`: resolves typed cadence, recurring limit, atomic initial-backfill intent and observation-order preferences through that same bounded ancestry, with distinct group/subscription/operation provenance and fresh independent operator bounds.
- `jobs`: validates fixed-size job state, fences attempt observations by job/incarnation/generation, bounds retries and retains cancellation/uncertainty until a definitive outcome.
- `subscriptions`: validates a fixed-size logical-item cycle budget, preserves consumed counts and closure on restoration, and checks original charge membership without charging replay again.
- `subscriptions::intervals`: plans exact anchored interval occurrences in finite bounded pages, with explicit all-missed/latest catch-up, current revision checks and clock-rollback preservation.
- `subscriptions::calendars`: selects finite calendar observations from one exact trusted ruleset, with separate occurrence/slot budgets, explicit gap/fold/month-overflow choices and cutoff-bound continuation. An explicit version1 checkpoint lets a trusted runtime restore bounded search without serializing the private cursor. It creates no timer or durable cycle.

These are pure rules, not authentication, complete authorisation, persistence or runtime concurrency enforcement. Numeric identity handles are internal inputs, not a wire or durable identity format. Job transitions must be authorized and committed by runtime before effects; rehydrating a snapshot does not reset attempts or resolve uncertain work. A stopped worker alone is insufficient evidence of a safe retry, verified content or remote completion.

Cycle receipts identify charges, not logical items or jobs. Runtime must prove the original exact item/input binding, current permission and durable deduplication, then commit item/job/count together. The pure budget does not discover sources, schedule intervals or prove database restart recovery; see [subscriptions](src/subscriptions/README.md).

From the repository root with the pinned Rust toolchain and locked workspace dependencies fetched:

```sh
cargo fetch --locked
cargo test -p taviolo-core --all-targets --locked --offline
cargo test -p taviolo-core --doc --locked --offline
cargo tree -p taviolo-core --locked --offline
```

The interval-only `resolve_discovery_policy` interface retains its interval behavior, unannotated empty-patch construction and Copy semantics. `resolve_discovery_preferences` additionally accepts a complete interval or civil calendar choice through `DiscoveryPreferencePolicy`, `DiscoveryPreferencePatch` and `DiscoveryPreferenceRevision`, using the same exact-revision resolver. A cadence replaces as a whole; calendar fields never blend across layers. It preserves the civil anchor, time, recurrence, zone/rules reference and gap/fold policies without converting them to seconds. Current callers must explicitly allow calendar preferences. Interval choices retain their minimum interval; both choices retain recurring-item, backfill-admission and recent-selection ceilings. These observations neither adopt timezone rules nor start a schedule.

Discovery policy resolution observes configuration only. Family persistence/adoption, pending-candidate selection and current effect enforcement remain runtime work; a result does not establish first-window evidence or publication-time ordering.

No SQLx, Axum, Tokio, HTTP DTOs or client-framework dependencies belong here. Other domain directories remain ownership placeholders.
