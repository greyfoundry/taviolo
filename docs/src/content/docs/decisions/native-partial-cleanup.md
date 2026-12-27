---
title: "ADR: Explicit native partial cleanup"
description: Durable deletion intent, exact archived-stage ownership and once-only retained reservation release.
---

**Status:** Accepted for the trusted native content capability. **Date:** 27 December 2026.

Explicit cleanup removes one retired streaming stage through the existing native content context. Record the intent before touching the file, observe removal, then confirm it through the sole database owner. Release the reservation once while preserving immutable attempt and cleanup history.

## Context and alternatives

[Partial reconciliation](/taviolo/decisions/native-partial-recovery) preserves files and their conservative maximum-byte reservations while releasing stopped execution slots. Repeated failures can exhaust the byte budget. Automatically deleting on cancellation would discard potentially useful partials. Releasing reservations from a missing-file check alone would have no durable deletion intent or recovery boundary. Keeping every reservation forever would block healthy work.

The selected protocol adds an explicit native operation rather than a generic deletion service, another scheduler or a second runtime. Filesystem deletion and SQLite commit are separate effects; neither their order nor an acknowledged call makes them one atomic transaction.

## Decision and ownership

`LocalContent::cleanup_partial(lease)` is an installation-owner capability. It accepts an exact retired lease, never a path or an arbitrary stopped flag. It needs neither the source decryption key nor a user job grant. These local capabilities are not remote credentials or permission to expose deletion over HTTP.

The existing bounded native activity registration excludes same-attempt writers and cleanup operations. A newer generation or unrelated download can continue within native limits. The store loads the archived streaming stage through its immutable stopped receipt, checking job, generation, incarnation, owner, root, phase and absence of a result. The live stage loader retains its current-generation checks. Prepared, completed, unretired and no-stage attempts cannot be cleaned up through this operation.

Migration10 adds immutable cleanup intents and confirmations. The intent commits before native effects. Native code validates the root, uses the exact generated stage name, rejects unsafe entries, validates an opened regular file, closes its handle, removes the name, synchronizes the directory where supported and observes absence again. Only that code can construct the private confirmation proof. Its exact activity guard survives admitted database work and abandoned reply delivery. Confirmation reloads the archive binding and releases the receipt's reservation once in the same transaction. Replay returns the historical release amount and never subtracts twice. Published migrations1–9 remain unchanged.

`recover_cleanups(after, limit)` resumes only committed, unconfirmed intents. Its bounded cursor includes both job and generation, and advances past individual failures. Unrequested retained stages remain untouched. A missing file after the committed intent can complete recovery. Failed deletion, synchronization or confirmation retains the intent and charge. An uncertain transaction is exactly replayable through the existing owned-store lifecycle.

Local operators can inspect `retired_partials` and choose one `RetiredStageId` through `cleanup_retired_partial`. The canonical nonzero 16-byte selector is not a credential or a path. Its immutable receipt restores the internal lease, then the same cleanup protocol revalidates eligibility before effects. Bounded inspection resolves cursors within the selected root and includes confirmed history with zero current charge. Unknown cursors fail without fallback. Existing unique-stage and job/generation indexes support these queries; no additional migration or deletion authority is introduced. The CLI exposes inspection and explicit one-stage cleanup without an automatic sweep.

## Filesystem and security limits

This records namespace absence and releases a logical temporary-byte reservation. It does not prove reclaimed blocks, free capacity, a total library quota or immediate physical erasure. Readonly files, directories and symbolic/reparse links are rejected. Unix also rejects multiply linked stages. On Windows the adapter closes its own deny-delete-sharing handle before removal; another handle can still prevent deletion. Windows hardlink identity is not certified. No file contents or readonly attributes are changed during cleanup.

The existing protected-root assumption excludes hostile external writers replacing entries during the close/remove interval. This is not a sandbox against a malicious process with installation-directory access. Symlink-safe opening does not turn pathname deletion into an atomic identity-checked unlink. Strengthening that boundary requires separate native API and platform qualification.

Unix synchronizes the staging directory; the existing Windows directory-sync helper provides no equivalent persistence guarantee. Process-kill recovery is distinct from hardware power loss, filesystem corruption, NAS failure or restoring mismatched backups. Startup does not scan every historical confirmed name. If a confirmed name reappears, explicit replay reports integrity failure and preserves it rather than deleting it again. Offline orphan inventory and storage-level recovery remain future work; use a consistent backup after unsupported storage failure.

## Evidence and verification

**Upstream facts:** [Rust removal](https://doc.rust-lang.org/std/fs/fn.remove_file.html) may defer actual reclamation. [Windows deletion](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-deletefilew) depends on handle sharing and closure. [Linux fsync](https://man7.org/linux/man-pages/man2/fsync.2.html) distinguishes file and directory synchronization. [SQLite WAL](https://www.sqlite.org/wal.html) operates on the local database, independently of content-file effects. Sources accessed 27 December 2026.

**Repository verification:** repeatable fixtures cover exact historical cleanup alongside a newer active writer and verified result, retained admission and replay, missing files, revoked grants and source-key loss, unsafe entries, failed confirmation, bounded recovery, immutable history, abandoned replies and owned child termination at durable boundaries. Migration fixtures retain historical source material, counters, stopped receipts and ledger checksums. Run the contributor checks for the current platform; these fixtures do not establish capacity, power-loss durability or complete platform support.

**Unresolved qualification:** physical quotas, offline orphan reconciliation, hostile-root races, Windows hardlink identity, directory durability on Windows, hardware power loss and network filesystems.

## Consequences, rollback and next work

Explicit cleanup permits useful work after an operator discards retained partials. Retry still creates a new generation and redownloads; range resume and automatic deletion policies remain separate. A removed partial cannot be restored by rolling back the database. Older v9 binaries refuse v10; restore a matching binary and consistent content/database backup rather than deleting migration history.

Joined dispatch and shutdown now use the same content authority. Persisted source cooldowns and measured resource-aware admission and scaling remain subsequent work. Revisit the deletion boundary if untrusted root writers or external storage become supported, and reconsider reservation size only with qualified physical inventory. [Rust remains the production runtime](/taviolo/decisions/runtime-and-coordination); this protocol introduces no dependency or BEAM requirement.
