# Persistence

Owns state-directory authority and bounded SQLite preparation. The runtime package's single [migration history](../../migrations/README.md) contains only the initial database-format identity marker. Repositories, application transactions and consistent backup/restore integration remain future work.

## State-directory authority

`StateAuthority::try_acquire(&Path)` requires a pre-existing, operator-controlled local directory. It resolves root aliases to a canonical path and opens `instance.lock` without following its final component. The opened object must be a regular, non-reparse file before an exclusive, nonblocking OS lock is attempted.

- Keep the non-Clone guard alive until every associated state-store user has closed. Its `root()` path is borrowed from the guard, not independent ownership authority.
- The lock handle is private; there is no early unlock or raw-handle accessor.
- Existing lock bytes are preserved and never interpreted as a PID or stale-lock record.
- Dropping the guard releases the handle. On Unix it explicitly unlocks before closing so a descriptor inherited between fork and exec cannot prolong dropped ownership; closing remains the fallback if unlocking fails. Never unlink, rotate, replace or clean up `instance.lock`, even after release: different file objects could otherwise allow independent owners.
- Unix requests mode `0600` for a new lock file, subject to a stricter umask. Existing permissions are not repaired. Windows disallows delete sharing while the handle is open.

## Errors and limits

`OwnershipError::AlreadyOwned` means actual lock contention. `InvalidLockFile` rejects an invalid opened object; resolution, open, metadata and other locking failures remain `Io` errors. No missing directory or unlocked fallback is created. Display text omits the state path; underlying I/O errors remain available through the error source.

The canonical directory, relevant parents and contents must remain stable and protected from untrusted writers. This implementation does not audit permissions, detect arbitrary hard links or confine a malicious directory writer. No-follow handling is additional protection, not a replacement for that prerequisite.

Network, remote and synchronised state directories are unsupported. Successful locking does not certify filesystem recovery semantics. The guard coordinates cooperating processes; it does not authenticate callers, fence remote effects, contain a process tree or establish SQLite durability.

## Database preparation

`prepare_database(&Path)` synchronously acquires authority before database metadata, connection or migration work. It uses only `state.sqlite3` under the canonical root: no caller-supplied SQLite URI, SQL, migration directory, dynamic extension or in-memory fallback. No connection, transaction or pool escapes; `DatabaseReport` contains copied native identity, sorted compile options and the latest SQLx ledger version.

A private named owner thread hosts a current-thread Tokio runtime independently of the caller. Every connection attempt is marked unconfirmed before opening. Only a successful awaited SQLx `Connection::close()` acknowledges closure; dropping a connection or calling `close_hard()` is not equivalent. Ordinary failures still await closure. Failed establishment, failed close or unwind with an unconfirmed attempt deliberately retains the lock handle until process exit, returning `ShutdownUnconfirmed` or `WorkerPanicked`. Stop/restart the process; never unlink `instance.lock` or delete a database/sidecar to release ownership.

Existing regular, non-link files receive read-only native/format/history checks before WAL or write admission. Unknown identities/schemas and incompatible, dirty, changed or future history are refused without logical schema/data mutation. Read-only inspection can touch SQLite coordination sidecars, so this is not a byte-for-byte filesystem immutability promise. Empty zero-ID schemas or the exact known empty SQLx ledger can recover the unapplied first migration.

Every write connection verifies foreign keys on, WAL, FULL synchronous mode, a 1000 ms busy timeout, `trusted_schema=OFF` and a 1000-page WAL autocheckpoint. Native checks verify the exact SQLite version/source identity, compile options, real temporary FTS5 behaviour and denied SQL extension loading. Postchecks verify complete compatible history, application identity, `quick_check` and foreign keys. The timeout/autocheckpoint are initial policy, not latency or WAL-growth guarantees.

`DatabaseError` display text excludes paths, SQL and configuration. Its sources retain diagnostic details and must not be sent to untrusted clients. Async callers need an appropriate blocking boundary. This is preparation/offline-administration infrastructure, not a live store, domain schema, backup mechanism or power-loss/platform certification.

See [runtime tests](../../tests/README.md) for native, lifecycle, public preparation and transactional recovery fixtures.
