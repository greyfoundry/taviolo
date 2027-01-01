# Credential integration

Owns local password credential lifecycle, bounded verification work and redaction. External-provider secret references and browser transport, device/API credentials remain separate work.

`CredentialService` uses the installation's typed `StoreClient`. Construct one service at a blocking startup boundary and share its clones: they share an explicit budget of 1-16 expensive password operations. Maintained `password-auth` 2.0 with its Argon2 feature generates/verifies scheme-1 encodings; no custom algorithm or token protocol is implemented. Password work runs outside SQLite, and cancelling a result waiter does not free its capacity until the actual work/secret cleanup finishes.

`Password` moves 1-1024 exact bytes into a zeroizing, non-Clone, non-serializable container with redacted Debug. The reader form accepts one bounded line, strips one final LF/CRLF and rejects empty, oversized, multiline or failed reads without retaining raw sources. This is memory hygiene for owned buffers, not a guarantee covering caller/allocator/OS copies, process abort or storage erasure. These input bounds are separate from future public account-strength/rate-limit policy.

`LoginName` is an exact case-sensitive 1-64 ASCII alphanumeric/`._-` handle with redacted Debug. The service binds it to an existing local principal. Bindings remain reserved after revocation and cannot be silently renamed/reassigned. Different principals may coexist; local IDs are neither credentials nor globally unique wire IDs.

- `set_password` creates at expected revision 0 or replaces at the exact current revision, advancing it by one.
- `revoke_password` clears the current verifier and advances an active revision. Repeating with the current disabled revision is a no-op.
- `inspect_password` exposes current revision/enabled metadata only.
- `authenticate` verifies outside the database actor, then rechecks that the exact credential revision is still active. Reset/revoke/re-enable during verification denies the old observation. Unknown/revoked names perform dummy verification and never authenticate through its result.
- `is_current` checks an observation against current state and its original service context. Service clones share that context; another service, even one with equal local IDs/revisions, cannot accept it. It is not a portable credential or later effect permit; session issuance rechecks in its own transaction.

Only the current verifier is retained in logical credential records. Old SQLite pages, WAL and backups are not securely erased by a password change. Scheme 1 admits only the pinned facade's recommended encoding; malformed/obsolete encodings fail closed before expensive verification. Dependency/default changes need explicit stored-scheme compatibility, covered by a synthetic persisted-format test.

Credential changes require the current prepared database schema and use the installation's owned connection with acknowledged transactions; final native closure belongs to store shutdown. They never initialize/migrate state implicitly or alter resource grants. Lost output can follow commit: inspect the current revision before choosing recovery; automatically advancing an expected revision is a new reset, not a retry. Fixed errors retain no passwords, handles, PHC strings, SQL or raw sources.

The [offline commands](../../../taviolo/README.md#local-password-administration) set/revoke/inspect under existing OS authority, accepting passwords from bounded piped stdin only. No password belongs in argv, configuration, manifests, job records or logs. TLS/listener composition, complete remote abuse controls, device/API credentials and scoped external-provider references are not implemented by this module.

## Native authenticated sessions

`credentials::sessions::SessionService` is the native application boundary for `login`, `issue`, `resume`, `is_current`, `check_permission`, `admit_http_job`, `logout` and `prune`. Construct it from the installation's `CredentialService` with a fixed lifetime of whole seconds in 1-2592000 (30 days). The private backend consumes maintained `tower-sessions-core` session lifecycle/identity APIs over the existing typed store; no separate database owner or memory fallback is installed.

`login` performs actual password verification, and `issue` accepts only an observation from the original credential service or its clones. Creation checks the exact active credential revision again inside its transaction. Password reset/revoke/re-enable invalidates older sessions permanently. Logout deletes exactly one session; another request that already loaded it cannot recreate it through a stale save. Replacement services must restore the bearer instead of accepting another service's in-memory observation.

`SessionToken::from_owned` validates a bounded canonical library ID in an owned zeroizing string. `expose_secret` is an explicit transport boundary; the type has no Display, Clone or serialization, and Debug is redacted. Restored observations expose principal/revision/expiry metadata only. `check_permission` observes the live session, active credential generation, current exact grant and operator restriction in one transaction. It is not permission for a later external effect.

Expiry is absolute, with no idle renewal. Save cannot extend expiry or change the principal/generation binding. The actor samples server UTC at decision time. Expiry at the exact boundary denies; observed expiry/revocation deletes the record, and backward time before issuance denies/deletes too. A reliable server UTC clock is required; arbitrary clock changes can change elapsed validity before expiration is observed.

Storage retains at most 32 rows per principal and 4096 per installation, including stale rows until maintenance. Creation and explicit `prune` each remove at most 64 expired/generation-invalid rows; active sessions are never silently evicted. On capacity, logout or bounded maintenance is required. ID collisions retry at most four creation attempts without overwriting an existing binding. Lost issuance output may leave an unreturned session until expiry/maintenance; failed delivery never proves no commit occurred, and retries remain subject to those caps.

Migration 5 adds immutable typed bindings without rewriting credential records or migrations 1-4. The state directory, SQLite pages/WAL and backups contain bearer material and need trusted local access protection; deletion is not secure erasure. Fixed errors do not retain bearer values, record JSON or raw library/SQL sources. Owned-buffer zeroization does not cover library/caller/allocator/OS copies or process abort.

This native interface requires no loopback HTTP. Browser cookies, HTTPS/proxy trust, CSRF/origin checks, remote rate limits, native/device/API access policy and external-provider secret references remain separate implementation gates before a network listener.

The crate-private job cancellation adapter passes a restored session as a
condition to one owned store transaction. It does not turn `check_permission`
into an effect permit. `session_job_tests.rs` uses only normal completed
logout, password revision, grant revocation, expiry, operator denial and a
separate service context to verify unchanged ready jobs after denial; the
current session cancels and repeats idempotently. No endpoint or external
provider is used by those synthetic in-process lifecycle cases.

`admit_http_job` is an explicit SDK composition for one direct HTTP intent.
It checks this service's restored session, current persisted binding, fixed
expiry, credential generation, library CreateJob grant and trusted operator
decision in the same owned transaction as the existing native admission policy.
The caller supplies checked source/request-key values and an explicit trusted
pending ceiling. That ceiling must not come from an untrusted request field.
Exact-input replay remains possible at capacity and after a normal cold session
restore. Lost delivery can follow commit; retry the same complete tuple.
This creates no grant, worker, source request or additional HTTP route.
