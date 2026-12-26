# Persistence

Owns state-directory authority and future SQLite connection policy, repositories, transaction composition and consistent backup/restore integration. Future migrations use the runtime package's single `migrations/` history; none exists yet.

## State-directory authority

`StateAuthority::try_acquire(&Path)` requires a pre-existing, operator-controlled local directory. It resolves root aliases to a canonical path and opens `instance.lock` without following its final component. The opened object must be a regular, non-reparse file before an exclusive, nonblocking OS lock is attempted.

- Keep the non-Clone guard alive until every associated state-store user has closed. Its `root()` path is borrowed from the guard, not independent ownership authority.
- The lock handle is private; there is no early unlock or raw-handle accessor.
- Existing lock bytes are preserved and never interpreted as a PID or stale-lock record.
- Dropping the guard releases the handle. Never unlink, rotate, replace or clean up `instance.lock`, even after release: different file objects could otherwise allow independent owners.
- Unix requests mode `0600` for a new lock file, subject to a stricter umask. Existing permissions are not repaired. Windows disallows delete sharing while the handle is open.

## Errors and limits

`OwnershipError::AlreadyOwned` means actual lock contention. `InvalidLockFile` rejects an invalid opened object; resolution, open, metadata and other locking failures remain `Io` errors. No missing directory or unlocked fallback is created. Display text omits the state path; underlying I/O errors remain available through the error source.

The canonical directory, relevant parents and contents must remain stable and protected from untrusted writers. This implementation does not audit permissions, detect arbitrary hard links or confine a malicious directory writer. No-follow handling is additional protection, not a replacement for that prerequisite.

Network, remote and synchronised state directories are unsupported. Successful locking does not certify filesystem recovery semantics. The guard coordinates cooperating processes; it does not authenticate callers, fence remote effects, contain a process tree or establish SQLite durability.

See [runtime tests](../../tests/README.md) for the executable ownership checks. Database lifetime integration, connection settings, migrations and fault recovery remain unimplemented.
