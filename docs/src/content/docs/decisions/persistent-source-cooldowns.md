---
title: "ADR: Persistent HTTP source cooldowns"
description: Scoped response feedback, durable admission gates and checked local administration through the existing store.
---

**Status:** Accepted for the trusted native HTTP capability. **Date:** 27 December 2026.

Persist relevant HTTP feedback before returning a source error. The existing Rust store owns cooldown state, response receipts and admission decisions. This adds neither a retry scheduler nor another runtime.

## Context and alternatives

The HTTP error's bounded `Retry-After` diagnostic cannot enforce a delay across restart. Its 86400-second cap must never turn a longer server instruction into permission to retry early. In-memory timers lose state, and one permanent task per subscription is unnecessary. A second queue or BEAM coordinator would duplicate ownership before a measured need exists.

An installation-wide remote host bucket would let one principal's source response pause other users. A redirect's `Location` is also insufficient authority to pause unrelated jobs for its target. The selected scopes preserve the original acquisition authority.

## Decision and ownership

| Response | Persisted scope |
| --- | --- |
| 429 or 503 | Actual responding host within the original principal and library pair |
| 301, 302, 303, 307 or 308 with a delay | Original job only |

Host normalization reuses the existing exact-host grouping across schemes and ports. It is an application policy, not a claim about the server's account, IP or domain-wide limits. Trusted operator ceilings remain independent. Future authenticated providers need an explicit account-scope decision; current requests send no ambient credentials.

Only the HTTP adapter can construct the response observation. The store verifies the exact durable attempt, generation, incarnation and process owner. A still-existing attempt may report safety feedback after cancellation, revocation or expiry; that does not authorize more I/O. Reconciled or replaced attempts are rejected. Before DNS and each connection attempt, the source checks current grants, the running lease and cooldowns for the actual destination. A target that becomes restricted before connection is deferred.

The bounded selector checks the original-host and job restrictions before claiming. Cooled candidates advance its finite cursor without consuming attempts, slots or byte reservations. A direct legacy claim also refuses restricted work. The joined run reports deferred cooldowns separately. Its configured fixed contexts can still initialize at startup; no adaptive growth follows from cooled backlog. Requests, logical jobs, native contexts and active resource use remain distinct metrics.

## Persistence and privacy

Migration11 adds a lazily registered policy key, current cooldown rows and immutable observation receipts. Published migrations1–10 remain unchanged. The same serial connection and transaction commit the bucket and receipt together. No key is created by migration, an empty scan or metadata inspection.

Host indexes use the pinned Orion high-level authentication API with an independently generated secret key. That key is encrypted with the existing acquisition key in a versioned envelope bound to the source-material and key identities. URLs and raw hostnames are absent from the policy tables and administrative output. This reuses established library primitives without a new key file or dependency. Database access still reveals timing, authority IDs, job relationships and activity volume; the acquisition key can decrypt protected source material.

The receipt key is job, generation and redirect hop. An exact duplicate returns current policy without extending it, including after administrative clear. A conflicting duplicate is rejected. New feedback only extends a deadline; a manual pause remains until an explicit checked clear. Missing or incorrect source keys fail enforcement closed. Listing and clearing metadata do not require that key and never recreate it or grant download authority.

## Time and recovery

Enforcement parses delay-seconds against conservatively rounded receipt UTC, or an HTTP date as absolute UTC. Zero and past values add no delay. Missing or invalid 429/503 values use a 60-second fallback. Ambiguous duplicate headers and valid unrepresentable delays require a manual pause. Long valid delays remain intact rather than using the diagnostic cap. A delayed redirect returns without contacting its target.

Persisted UTC deadlines survive process restart. Observed backward time is rejected. Large forward clock changes, inconsistent restores and the correctness of the host clock remain operational risks. A manual pause has no time-based expiry.

Admitted feedback finishes even if its reply is abandoned. A request marks feedback pending before enqueue and clears that marker only after acknowledged success. Terminal timeout, cancellation, stop or authority errors cannot mask an unacknowledged write as an ordinary network failure. Unknown or failed feedback persistence stops coordinator admission and drains owned work. It never frees business leases, deletes partials or reports successful content. There is an unavoidable gap between receiving external headers and committing an observation: only committed feedback is guaranteed after a crash. Process supervision cannot erase that gap or provide exactly-once remote effects.

Cooldowns do not retire failed attempts or automatically retry them. Existing native reconciliation, retained-byte accounting and explicit retry policy remain authoritative. A requested retry can still be deferred by source policy.

## Local administration

`list-source-cooldowns` uses an installation-local nonzero 32-character lowercase hexadecimal selector and a bounded keyset cursor. It reports scope, authority IDs, revision, observed job/generation/status and deadline or manual pause, including cleared history. Unknown or foreign cursors fail without restarting the list. The selector is neither a credential nor a path.

`clear-source-cooldown` requires the exact inspected revision, increments it and clears the restriction. Stale revisions cannot clear newer feedback. The operation changes no jobs, files, leases, grants or charges. Output may fail after commit: inspect current metadata before deciding whether another clear is appropriate. Automatically incrementing the expected revision would defeat the check. A genuinely new response can impose another restriction.

## Evidence and limits

**Upstream facts:** [RFC9110 section10.2.3](https://www.rfc-editor.org/rfc/rfc9110.html#section-10.2.3) defines seconds/date syntax and 503/redirect delay semantics. [RFC6585 section4](https://www.rfc-editor.org/rfc/rfc6585.html#section-4) leaves 429 identity and counting scope to implementations. Sources accessed 27 December 2026. The principal/library scope and fallback above are Taviolo policy choices.

**Repository results:** controlled local HTTP fixtures exercise a two-day response across restart, redirect isolation, actual target gating and an owned process killed and reaped after committed feedback. Store tests cover authority isolation, duplicate receipts, stale attempts, key loss, checked clear, bounded cursor progress, temporal boundaries, ignored/aborted writes and abandoned replies. Production-query plan checks use unique job/authority-host/selector indexes and primary-key pagination without a temporary sort. These are correctness observations, not constant-time SQL, supported subscription capacity or throughput measurements.

The genuine synthetic v10 fixture preserves earlier ledger entries, source ciphertext, native bytes, keys and cleanup history across migration11. It also exercises offline content, pending cleanup and an old encrypted request. This is an upgrade regression, not general backup restoration or hardware power-loss certification.

**Unresolved:** automatic retry/backoff and jitter, provider/account policies, fair resource admission under mixed heavy workloads, row retention, useful-work performance measurements, adaptive workers, NAS and endurance qualification remain separate work. Receipts and cleared rows currently accumulate; bounded reads do not cap disk growth.

## Packaging, rollback and reconsideration

The change uses the existing Rust executable, SQLite owner and locked dependencies. No manually installed runtime or new service is required. Older binaries refuse schema11; do not downgrade in place or edit the migration ledger. Recovery to an older binary needs a consistent pre-upgrade backup of database, keys and content, with reconciliation of later external effects.

Reconsider scoping when authenticated providers arrive, retention when measured database growth warrants it, and worker/runtime choices after equivalent useful-work and failure-recovery measurements. Preserve one domain and database authority throughout.
