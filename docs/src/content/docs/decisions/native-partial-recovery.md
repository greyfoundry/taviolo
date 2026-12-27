---
title: "ADR: Native partial recovery and resource accounting"
description: Why stopped native attempts release execution slots while their partial files and byte reservations remain retained.
---

**Status:** Accepted for native HTTP/storage composition. **Date:** 27 December 2026.

Separate stopped execution from retained temporary bytes. Reconcile an exact native attempt through the existing database owner, preserve its partial file, and charge its conservative byte reservation until a separately verified cleanup operation exists. An explicit retry uses a new generation and stage.

## Context and alternatives

The [HTTP source](/taviolo/decisions/native-http-source) owns networking until stopped acknowledgement, and its caller owns the native writer throughout acquisition. Errors previously retained both the active attempt and its maximum-byte reservation. Repeated transient failures would exhaust execution slots even when their work had stopped. Releasing every charge would instead forget retained partial storage. Requiring deletion first would discard potentially valuable large partials and introduce filesystem/transaction crash boundaries before a cleanup protocol existed.

Retaining every active slot is conservative but prevents useful recovery. Blindly releasing on lease expiry cannot prove effects stopped. Deleting all partials cannot preserve data safely. The selected approach releases confirmed native execution while retaining byte accounting. A global all-writer barrier was rejected because continuous healthy downloads could starve recovery; exact-attempt exclusion permits unrelated work to continue.

## Decision and ownership

The unique content context registers active native operations by exact lease, bounded by its existing native permits. Writers, sealed/publication handles, prepared recovery and reconciliation retain that registration through file closure or the owner transaction. Conflicting same-attempt operations return busy. The private stopped proof carries the registration through accepted database work, including abandoned reply delivery. No mutex is held across file/database work, and no task or registration exists for each idle subscription.

Migration9 adds immutable stopped-attempt receipts and a retained-byte counter. One transaction validates the original lease/incarnation/storage, rejects prepared work, records the historical outcome, transfers the byte charge, deletes the exact active attempt and persists the existing core state transition. The same SQLite authority owns all of it. Migration files1–8 remain unchanged. There is no new dependency or production runtime.

Cancellation wins an explicit fail/retry request. Retry respects the consumed attempt budget and requires the current original scope's job grant when it would make work runnable. Explicit failure can reconcile after permission or source-key loss. Exact replay returns the historical outcome; it cannot act on a newer generation. Changed policy/time conflicts. Prior-run recovery uses bounded cursor batches, skips prepared work and does not decrypt source inputs.

Claim admission counts active maximum bytes plus retained maximum bytes; active attempt count controls execution slots. A streaming stage retains its full declared reservation even if its file is missing, short or corrupt. A claim with no stage retains zero native bytes. These are accounting observations, not measured disk usage, free-space admission or OS-enforced quotas. The subsequent [explicit cleanup protocol](/taviolo/decisions/native-partial-cleanup) can release these reservations after namespace removal; retirement itself preserves them.

## Evidence, failure and security

**Upstream facts:** [Rust file removal](https://doc.rust-lang.org/std/fs/fn.remove_file.html) need not immediately reclaim a file, and [Windows deletion](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-deletefilew) depends on handle/sharing rules. SQLite documents its [transaction guarantees](https://www.sqlite.org/atomiccommit.html) and separate [WAL mechanism](https://www.sqlite.org/wal.html); these do not make unrelated filesystem effects atomic. Sources accessed 27 December 2026. This slice deliberately performs no partial-file deletion.

**Repository evidence:** controlled interrupted HTTP acquisition retries into a verified asset while retaining the original partial and its charge. Tests exercise live-writer exclusion, unrelated work, prepared-result protection, historical replay after another generation, cancellation/revocation/budget limits, bounded prior-run recovery without source keys, transaction rollback and abandoned replies. Owned child processes are killed and reaped before and after retirement, then accounting and actual partial bytes are checked after reopening. The v8-to-v9 fixture preserves historical metadata, encrypted inputs, key bytes and ledger checksums. These are scoped functional tests, not capacity, hardware power-loss, physical disk-full or arbitrary engine isolation evidence.

The capability is privileged native composition. Lease IDs are not remote credentials, and this proof does not establish that an arbitrary external process or remote side effect stopped. Future providers must qualify their own joined/stopped boundary. No content is executed, deleted, exposed across library scope or marked successful from a partial receipt. Unknown transaction outcomes remain inspectable and exactly replayable.

## Consequences and next work

Stopped partials no longer have to occupy execution slots forever. Preserving conservative byte reservations can block further admission despite small actual files; callers need to expose that reason. A new generation redownloads from the original request rather than resuming ranges. No automatic retry dispatcher is introduced.

[Explicit cleanup and retained-byte release](/taviolo/decisions/native-partial-cleanup) follow this retirement protocol. Next work is joined dispatch, source/domain limits and measured resource-aware scaling. Reconsider conservative charging when qualified physical inventory/resume is available. Reconsider the runtime only with evidence under the existing [runtime decision](/taviolo/decisions/runtime-and-coordination). The old v8 binary refuses the newer schema; rollback needs a matching binary and consistent backup, not deleting history or files.
