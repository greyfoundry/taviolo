---
title: Native verified content
description: Owner-borrowing native files, bounded storage and recoverable verified acquisition results.
---

**Status:** Accepted for supplied-byte native storage. **Date:** 27 December 2026.

## Context and decision

Durable acquisition claims reserve work but do not prove bytes exist. Completing an acquisition needs evidence from stopped native ingestion, actual stored bytes and the original attempt, while filesystem publication and SQLite remain separate operations.

Use one Rust native content adapter borrowing the existing installation owner. Writers, sealed/published guards and readers retain that borrow and physical permits. Native file/hash operations run on the caller's owned or scoped blocking context; typed metadata commands run on the existing bounded SQLite actor. No second runtime, database owner, service or generic completion-receipt API is added. The [Rust coordination decision](/taviolo/decisions/runtime-and-coordination) remains unchanged.

Migration8 adds a storage identity, immutable blob/location/asset metadata and durable stage/result bindings. A stage commits before file creation. Ingestion accepts bounded chunks and exact offset retries. Sealing stops writes, syncs and rehashes actual bytes before committing a prepared finalization witness. Publication creates a new hard link or verifies an existing equal object. The final transaction records one logical asset/result, completes the exact fenced attempt and releases its reservations together. Independent jobs may share physical bytes while keeping separate logical assets.

## Evidence and alternatives

The upstream [`hard_link` contract](https://doc.rust-lang.org/std/fs/fn.hard_link.html) rejects an existing destination and commonly requires one filesystem. It supports publication without overwriting; an ordinary overwrite-capable move/copy is unsuitable here. Taviolo verifies existing destinations rather than replacing them. No fallback silently weakens this behavior.

[`File::sync_all`](https://doc.rust-lang.org/std/fs/struct.File.html#method.sync_all) exposes synchronization errors that dropping a file does not report. Taviolo uses explicit synchronization before prepared evidence and, on Unix, directory synchronization before result commitment. These are OS contracts, not universal hardware durability guarantees. [SQLite's atomic-commit assumptions](https://www.sqlite.org/atomiccommit.html) and [WAL's same-host requirement](https://www.sqlite.org/wal.html) do not make external files part of a database transaction. Primary sources accessed 27 December 2026.

An open mutable file returned to callers, detached ingestion tasks or caller-created success receipts would weaken ownership/evidence. A generic workflow framework or BEAM subprocess adds complexity without a demonstrated benefit to these file operations. A second scheduler is unnecessary. HTTP source and async coordinator ownership will be integrated separately with the same native/storage authority.

## Recovery and security

Native metadata binds the job, execution incarnation, attempt generation, store run, storage identity, digest and length. An internal proof is constructed only after native verification. Completion replays resolve to the original asset. An abandoned reply cannot cancel an accepted transaction; shutdown drains admitted work before releasing the root. No exactly-once claim extends to arbitrary external systems.

Prepared recovery examines a bounded cursor batch and verifies actual final/staged bytes before completing the original attempt. It needs no source key. Streaming partials have no positive finalization witness and remain retained and charged. Missing/wrong registered storage identities are not regenerated. A blocked file produces a recovery record; callers advance the cursor and apply backpressure rather than looping on the same row.

Fixed generated stage/object names exclude supplied URL paths and filenames. The adapter never executes content. Reads check current scoped grants, use bounded chunks and mark earlier chunks unverified until the final length/checksum/EOF check. Historical verification metadata is not perpetual integrity or remote authenticity. Unix uses private permissions, no-follow/nonblocking regular-file opens and held/named identity checks. Windows uses non-reparse handles and denied write/delete sharing under a protected inherited ACL. Hostile root writers and arbitrary Windows hard links remain outside the certified boundary.

## Repository validation and limits

Application tests exercise supplied bytes, actual offline reads after a controlled source closes, corruption/truncation, existing-file preservation, deduplication, permission revocation, cancellation races, transaction failure and dropped result delivery. Owned child processes are killed and reaped at streaming/prepared/published boundaries before reopening and reconciling. Deterministic write/sync faults test preservation of partial effects. Migration fixtures compare prior checksums, source material, claims and counters across the upgrade. These cases are correctness/recovery evidence, not capacity benchmarks.

Unix includes symlink/FIFO fixtures; Windows requires an explicit native-content symlink test in CI in addition to the default suite. A local environment without link-creation privilege cannot substitute a default-suite pass for that gate. The [component contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/content/README.md) records commands, ownership and the remaining scope.

## Consequences and reconsideration

There is no new production runtime or installer dependency. Storage requires a protected stable local filesystem with working hard links. Readback verification adds I/O; it is deliberate evidence before asset success. Bounded buffers/handles do not impose total storage quotas or prove scheduler throughput. HTTP connection policy, free-space/total-quota admission, streaming-partial cleanup/retry, retention, restore orchestration and remote storage remain subsequent work.

Rollback to a binary knowing only migration7 refuses the newer database; migrations1-7 remain unchanged. Do not delete history or files to force compatibility. Recover with a matching binary and consistent backup; general downgrade/restore orchestration is not implemented.

Reconsider physical publication for a qualified filesystem without hard links, measured I/O bottlenecks, or a defined NAS/remote-storage protocol. Reconsider runtime composition only with measured workload evidence and one authoritative state owner. Hardware power loss, full-disk campaigns, hostile filesystem races, large-file endurance and a supported-platform matrix remain unresolved qualification work.
