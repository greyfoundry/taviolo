# Credential integration

Owns local password credential lifecycle, bounded verification work and redaction. External-provider secret references and browser/device/API session credentials remain separate work.

`CredentialService` uses the installation's typed `StoreClient`. Construct one service at a blocking startup boundary and share its clones: they share an explicit budget of 1-16 expensive password operations. Maintained `password-auth` 2.0 with its Argon2 feature generates/verifies scheme-1 encodings; no custom algorithm or token protocol is implemented. Password work runs outside SQLite, and cancelling a result waiter does not free its capacity until the actual work/secret cleanup finishes.

`Password` moves 1-1024 exact bytes into a zeroizing, non-Clone, non-serializable container with redacted Debug. The reader form accepts one bounded line, strips one final LF/CRLF and rejects empty, oversized, multiline or failed reads without retaining raw sources. This is memory hygiene for owned buffers, not a guarantee covering caller/allocator/OS copies, process abort or storage erasure. These input bounds are separate from future public account-strength/rate-limit policy.

`LoginName` is an exact case-sensitive 1-64 ASCII alphanumeric/`._-` handle with redacted Debug. The service binds it to an existing local principal. Bindings remain reserved after revocation and cannot be silently renamed/reassigned. Different principals may coexist; local IDs are neither credentials nor globally unique wire IDs.

- `set_password` creates at expected revision 0 or replaces at the exact current revision, advancing it by one.
- `revoke_password` clears the current verifier and advances an active revision. Repeating with the current disabled revision is a no-op.
- `inspect_password` exposes current revision/enabled metadata only.
- `authenticate` verifies outside the database actor, then rechecks that the exact credential revision is still active. Reset/revoke/re-enable during verification denies the old observation. Unknown/revoked names perform dummy verification and never authenticate through its result.
- `is_current` checks an observation against current state and its original service context. Service clones share that context; another service, even one with equal local IDs/revisions, cannot accept it. It is not a portable credential or later effect permit; future session issuance must recheck in its own transaction.

Only the current verifier is retained in logical credential records. Old SQLite pages, WAL and backups are not securely erased by a password change. Scheme 1 admits only the pinned facade's recommended encoding; malformed/obsolete encodings fail closed before expensive verification. Dependency/default changes need explicit stored-scheme compatibility, covered by a synthetic persisted-format test.

Credential changes require current prepared database version 4 and use the existing acknowledged-close owner boundary. They never initialize/migrate state implicitly or alter resource grants. Lost output can follow commit: inspect the current revision before choosing recovery; automatically advancing an expected revision is a new reset, not a retry. Fixed errors retain no passwords, handles, PHC strings, SQL or raw sources.

The [offline commands](../../../taviolo/README.md#local-password-administration) set/revoke/inspect under existing OS authority, accepting passwords from bounded piped stdin only. No password belongs in argv, configuration, manifests, job records or logs. Network login, sessions, CSRF/TLS, remote abuse controls, device/API credentials and scoped external-provider references are not implemented by this module.
