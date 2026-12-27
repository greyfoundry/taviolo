---
title: "ADR: Joined native HTTP execution"
description: Reusable bounded native contexts, responsive lease coordination and actual shutdown ownership under the existing Rust authority.
---

**Status:** Accepted for fixed native HTTP execution. **Date:** 27 December 2026.

## Context and decision

Durable selection, native file lifecycle and owned HTTP transport existed independently. Running synchronous acquisition on the scheduling/database thread would block coordination. Spawning detached work for every request would lose the borrowed content lifetime and a reliable stop boundary.

Use one blocking run that borrows the existing native content capability, consumes one fresh HTTP source and owns fixed reusable scoped OS workers. All created contexts acknowledge readiness before claims. The same bounded SQLite actor retains domain, grant, attempt and reservation authority; only ephemeral context/host/cursor state belongs to the coordinator. No schema, dependency, extra production runtime or manually administered service is introduced.

Each idle worker can receive one committed claim. Original-host exclusions and current active plus retained-byte admission precede handoff. Completion must match the assigned worker and exact lease before its context is reused. A stopped transport receipt releases transport capacity; native execution remains owned through seal, verification, publication and commit. These are separate resource lifetimes.

## Alternatives and trade-offs

Per-request OS threads or detached native tasks would grow with queued work and complicate borrowed lifetime/recovery. Executing native acquisition directly on the coordinator would delay lease renewal during blocking file work. A second queue/state owner or BEAM coordinator adds ownership and packaging costs without measured benefit for this boundary. Retain the [Rust runtime decision](/taviolo/decisions/runtime-and-coordination) and compare equivalent useful workloads before changing it.

Fixed scoped contexts provide explicit ownership, bounded handoff and a testable baseline. Idle contexts still consume platform resources and blocking filesystem calls can wedge them. Explicit limits precede adaptive sizing; request count, I/O slots, native contexts, CPU units and durable byte reservations remain different quantities. External privileged callers can still contend for native permits, and host hints do not establish universal domain limits.

## Failure, recovery and security

A concurrent coordinator renews exact nonshortening leases while native workers block. Busy renewal requests remain retryable with bounded diagnostic deduplication. Source-key loss and never-admitted queue pressure pause admission; uncertain claim delivery, unconfirmed closure and other global state/storage failures stop it. Per-attempt denied/stale observations preserve their fences and resources. Database or scheduling delays can still cause expiry; no renewal timer guarantees recovery.

Bounded output backpressures admission while completions, renewal and stop continue. A finished negative acquisition preserves its job, partial and reservation for explicit reconciliation. It is not an implicit failure/retry/deletion transition. Source HTTP errors remain fixed categories; raw URLs, host labels, payloads, paths and underlying error chains are excluded from run diagnostics. Actual connection policy/TLS checks remain in the source adapter.

Stop closes handoffs, cancels networking, drains accepted work, joins native contexts and then joins the source. The content/root owner remains borrowed throughout. Startup failure admits no claims. Worker/coordinator panic, failed handoff, duplicate completion and abandoned output preserve uncertainty instead of inventing success. Scoped unwind also stops/joins owned work. No deadline certifies termination of wedged OS storage I/O, and no exactly-once notification/remote-effect guarantee is made.

Unavailable selection delivery can hide a committed claim whose lease was never received. The report's known-lease list cannot enumerate it. Stop admission and use durable recovery after acknowledged ownership closure; unconfirmed closure instead requires process restart. An empty reported list is not evidence of no unknown commit.

## Evidence and limits

The official [scoped thread builder](https://doc.rust-lang.org/std/thread/struct.Builder.html#method.spawn_scoped) documents fallible borrowed thread creation. Tokio's pinned [bounded sender](https://docs.rs/tokio/1.55.0/tokio/sync/mpsc/struct.Sender.html) supplies ordinary-thread delivery and capacity reservation; pending event values stay outside cancellable send futures. References and exact pinned source reviewed 27 December 2026.

Repository fixtures exercise multiple real HTTP acquisitions followed by source-closed offline verification, actual OS-thread reuse, native writers held beyond an original lease with full observation output, recovery from a busy renewal, host deferral, source failure isolation, retained-byte pressure across runs and bounded output. Negative cases include partial startup, failed handoff, panicked native work, mismatched/duplicate completion, bounded owned-child coordinator unwind and actual process kill followed by explicit retained-partial recovery. Published migrations 1–10 and dependency selections remain unchanged.

These are correctness observations, not subscription-capacity, CPU/RSS, throughput or hardware durability measurements. The run does not yet persist source cooldowns, orchestrate Retry-After, discover subscriptions, provide automatic retries, guarantee mixed-cost fairness, enforce physical quotas or choose adaptive worker counts. Those policies and unattended host composition remain separate gates. There is no new exposed application service.

## Rollback and next work

Stop and actually join an active run before removing its host integration. Inspect durable assets, partials and uncertain leases through existing recovery APIs; reverting code does not undo claims or effects. No database downgrade is needed because no migration was added.

[One-target native commands](/taviolo/decisions/native-content-commands) now compose this run for explicit local fetching and offline access. Next establish persisted source/rate policy and unattended host composition, then collect repeated fixed-baseline useful completions, eligible wait, CPU/RSS, database contention, native startup/drain and resource-pressure measurements. Use those to evaluate fairness and resource-aware growth with hysteresis. Reconsider native permit reservation if privileged caller contention is material, and reconsider another runtime only with comparable measured advantages and preserved state ownership/packaging.

## Source policy follow-up

The later [persistent source cooldown decision](/taviolo/decisions/persistent-source-cooldowns) adds schema11 response receipts, scoped host/job restrictions and checked local administration through the existing store. Its enforcement preserves long delays beyond the bounded HTTP error diagnostic and defers claims and actual connections. Earlier statements here deferring persistence describe this decision's original scope. Automatic retry, measured adaptive scaling and unattended hosting remain separate work. Schema11 requires its own upgrade/rollback boundary; do not downgrade an upgraded installation with an older manifest.
