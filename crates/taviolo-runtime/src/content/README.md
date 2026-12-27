# Native verified content

Blocking local storage under a borrowed installation owner. Writers, sealed/published guards and readers keep that owner borrowed while native handles are in use. File operations and maintained streaming checksums run on the caller's owned blocking context; the database actor runs only typed metadata transactions.

This component stores and verifies bytes supplied by a trusted native producer. It does not implement an HTTP source, attest remote authenticity, execute downloaded files or provide a deployed content service. The storage contract and tests accompany the implementation; physical power-loss and broader filesystem support require separate qualification.

## Ownership and limits

`LocalContent::open(&StoreOwner, max_writers, max_readers)` requires current prepared state and permits one native context per owner. Each independent handle limit is 1-256; a physical writer keeps its permit through sealing, publication and result acknowledgement. Readers have a separate bounded pool. No permanent task, OS process or timer is allocated per queued job. Durable attempt slot/maximum-byte reservations remain separate from physical handle limits.

Use these synchronous methods from an owned or scoped blocking context. They do not spawn tasks or expose raw files, paths, arbitrary callbacks or SQL. Borrowed guards prevent moving/shutting down the owner while a guard remains in use. Metadata commands use the same bounded store queue and one SQLite connection; accepted operations finish even when their result receiver disappears. File/hash work never runs on the database actor.

## Staging and finalization

1. Claim an authorized acquisition and pass its opaque lease to `begin`. Commit an exact stage plan before creating a new private file; never truncate an existing stage.
2. `append(expected_offset, bytes)` accepts nonempty chunks up to 256KiB and enforces the job's actual byte ceiling. An exact earlier chunk can be replayed after uncertain output; different bytes or invalid/overlapping offsets fail. A partial I/O failure faults the writer and preserves the partial file.
3. `seal` stops ingestion, syncs/closes the writable handle, reopens read-only and verifies the actual length/checksum with bounded buffers. Only then does it commit the prepared digest/length witness.
4. `publish` creates a new hard link in the local object directory. If the destination exists, verify its full bytes instead of replacing it. Unsupported hard-link storage fails explicitly; no overwrite fallback exists.
5. `commit` checks the held native file and passes an unconstructible private proof to the metadata transaction. That transaction binds the original job, incarnation, generation, owner, storage identity and digest/length; records one immutable logical asset/result; completes the original attempt; and releases its exact reservation. A same-result replay returns the same asset. Separate jobs with equal bytes retain separate logical assets but share physical bytes.

The final object name is a checksum; stage names are generated identities. Neither uses supplied filenames, URL paths or queries. Source material is never included in content diagnostics. Objects are immutable through this API. Destruction closes owned handles but never guesses that an incomplete job succeeded or that its reservations can be released. After positive result acknowledgement, cleanup may remove only that stage's alias; failed alias cleanup leaves recoverable extra storage.

## Reads and recovery

`open_asset` and `verify_asset` require the current principal/library `ReadCatalogue` grant and operator authorization. Each read chunk rechecks the grant. Cross-scope handles reveal no path. `AssetReader` emits at most256KiB per chunk; earlier chunks are unverified until the final length/checksum/EOF observation. Consumers needing verified-before-exposure semantics must finish verification or stage their own output before use. Empty assets emit one empty verified final chunk. Metadata's `verified_at` describes a past observation, not perpetual live integrity.

After uncertain output, inspect the original scoped job's `acquisition_result`. `recover_prepared(after_job, limit)` examines at most255 prepared rows, verifies final bytes or verifies/publishes the original prepared stage, then commits/replays the exact result. It can recover a prior owner's positive witness without the acquisition source key. Per-file failures are reported as bounded blocked records; continue from `last_examined` so one bad row does not starve later rows. The caller schedules further batches with backpressure.

Streaming partials have no prepared witness and are not resumed, discarded or automatically retried. Their files and reservations remain retained. Missing/wrong registered storage identities, wrong final bytes and unknown database outcomes require explicit recovery; never delete state, lease rows or unrelated files to manufacture capacity. Stop the owner and restore a consistent database/content identity/content backup when required. This component does not implement general backup/restore incarnation safety.

## Filesystem and verification scope

Storage is fixed under `content-v1/{identity,staging,objects}` in the stable protected local state root. New identity creation is exclusive and synced before database registration; valid orphan adoption syncs again. A missing, partial or wrong registered identity is never regenerated. Unix enforces private directories/files, rejects symlinks/nonregular files, uses nonblocking no-follow opens, checks held/named device/inode identity and syncs directories. Windows uses non-reparse regular handles with write/delete sharing denied and relies on the protected root's inherited ACL. Arbitrary Windows hard-link detection, hostile root writers, network filesystems and hardware power-loss durability are not certified.

Tests cover real stored bytes and offline reads after a controlled source closes, corruption/truncation, physical deduplication, wrong-existing-file preservation, cancellation/revocation, scoped permissions, actual owned child termination at streaming/prepared/published boundaries, bounded recovery, failed transactions, abandoned replies and deterministic partial-write/sync failures. Default Windows tests do not establish symlink handling: the separately listed and explicitly executed `windows_native_content_symlink_is_rejected` is a mandatory Windows CI gate. Unix additionally tests file/directory links and a FIFO through a kill/reap-bounded child.

No total storage quota, free-space admission, physical disk-full campaign, NAS support, 70GB power-loss campaign, load/soak capacity, production HTTP/TLS/redirect policy, retention or automatic partial-file cleanup is claimed. Keep checksums distinct from source authenticity and process-crash tests distinct from power-loss qualification.
