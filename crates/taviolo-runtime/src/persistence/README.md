# Persistence

Owns state-directory authority, bounded SQLite preparation and trusted-local transactions. The single [migration history](../../migrations/README.md) contains authority, profiles, credentials/sessions, acquisition intents/leases and verified content metadata. Richer catalogues and consistent backup/restore integration remain future work.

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

`DatabaseError` display text excludes paths, SQL and configuration. Its sources retain diagnostic details and must not be sent to untrusted clients. Async callers need an appropriate blocking boundary. Preparation itself returns no live store and is not a backup mechanism or power-loss/platform certification.

## Trusted-local authority

`local_authority::provision_local_scope(root, &ProvisioningKey)` creates one principal record, one library-scope record, one `ReadCatalogue` grant and one retry receipt in a transaction. These are authority records, not login accounts or content catalogues. Callers must already be trusted to administer the selected root under its OS permissions; no remote caller is authenticated.

The operator chooses a case-sensitive retry key: 1-64 ASCII letters, digits, `.`, `_` or `-`. Validation precedes state access; Debug and errors omit the key. It is a retry identity, never a credential. The [offline CLI](../../../taviolo/README.md) exposes explicit provisioning.

- Same key returns the original principal/library IDs. It never re-adds a revoked grant. A different key creates a genuinely new scope, not a recovery substitute.
- IDs are positive signed 64-bit SQLite allocations represented losslessly by core's internal handles. They are database-local, not globally unique, secret or a wire-format promise. Committed automatically allocated IDs are not reused in intact history; allocation exhaustion fails, with no random fallback. Unpublished rolled-back allocations may be reused.
- `check_local_authority` observes an exact current principal/library/action grant, then applies core's operator-restricted rule. Unknown/revoked grants deny. Operator denial and impossible IDs deny without I/O. A result is only an observation, not a permit for later effects after ownership is released.
- `revoke_local_grant` removes only the exact grant and returns whether a row changed. Repetition returns false; identities and retry receipts remain. These offline functions do not delete identities or manage credentials. The owned `StoreClient::grant_local_action` separately provides explicit privileged operator grants to existing identities; provisioning itself stays read-only and replay never regrants.
- Provisioning can initialize/upgrade an admitted store. Check/revoke require an existing current database; they do not create or migrate it. All three operations acquire exclusive ownership before database inspection, perform fixed SQL with bounded result sizes and return only after acknowledged closure.

Statement failures explicitly roll back. Commit/rollback errors return `OutcomeUnknown`, not a claim that nothing committed. A committed result may also be followed by failed closure: `ShutdownUnconfirmed` retains authority until process exit. After any required restart, retry provisioning with the **same root and key**; inspect/retry the same exact revoke rather than changing scope. Output failure can likewise follow commit.

`AuthorityError` contains no paths, key values or raw source chain. No raw SQL, callback, connection, transaction or pool is exposed. Complete history/integrity checks can scan existing state; “bounded” is not a filesystem-latency or total startup-time guarantee.

Database version 12 is separate from bootstrap JSON version 1. Never edit applied SQL/checksums, reset identity allocation, remove retry receipts or delete lock/database/sidecar files to recover. Restoring/cloning databases still needs a future incarnation/restore design; these IDs do not certify restored-state safety. Native password/session authentication is described in the credential module; network/device/API credentials and effect-time authorization remain separate work.

## Immutable local profile revisions

`local_profiles::revise_local_profile(root, library, &ProfileKey, expected_revision, parallelism)` stores one nonzero 16-bit desired parallelism value per immutable revision. A chain belongs to one existing library and case-sensitive key of 1-64 ASCII letters, digits, `.`, `_` or `-`. Keys have redacted Debug; local IDs and names are storage selectors, not authenticated caller claims.

Zero expects a previously absent chain; an edit targets exactly `expected_revision + 1`. The expected revision must fit below the signed 64-bit maximum. Inside one immediate transaction, an identical existing target returns its original snapshot even after later edits. Different target contents, stale heads or gaps conflict without replacing history. A new edit uses the observed head, even if its desired value repeats an older value. The schema also rejects updates, deletes, replacement and nonsequential inserts.

`explain_local_profile(root, library, &key, revision, explicit_parallelism, operator_ceiling)` selects an exact positive revision. Core policy chooses the explicit replacement or stored value and checks the **current** ceiling without clamping. An old stored value can exceed a tightened ceiling; a valid explicit replacement may fit. Explanation returns the stored snapshot, effective value, source and current ceiling. It is copied data after closure, not permission, a reservation or concurrency enforcement.

Both APIs require an existing fully current database and exclusive ownership. They do not create or migrate state; use explicit preparation first. Missing exact selections return `NotFound`; invalid IDs/revision bounds and known scalar-policy failures are rejected before state I/O. `ProfileStoreError` retains no key/path/SQL or underlying source chain. Statement failures roll back, commit/rollback uncertainty returns `OutcomeUnknown`, and unconfirmed closure retains ownership until process exit. After any required restart, retry the **same library/key/expected revision and complete desired value**. Advancing the expected revision is a new edit, not recovery from lost output.

Database migration 3 introduces profile schema 1 while preserving migrations 1/2. The [offline CLI](../../../taviolo/README.md) exposes explicit revision and explanation commands using the current configuration ceiling. This bounded runtime API does not add inheritance, presets, remote authorization, secrets, live execution or profile deletion.

## Installation-owned store

`store::StoreOwner::open(root, queue_capacity: NonZeroU16)` synchronously acquires the same root authority and validates an existing fully current database. It never prepares, creates or migrates state. Async server composition must perform this startup at a blocking boundary. Keep the non-Clone owner for the installation lifetime and use `owner.client()` for cloneable privileged in-process clients. Do not separately acquire `StateAuthority` around it or invoke the offline root-acquiring APIs while it owns that root.

The client's asynchronous `provision_local_scope`, `check_local_authority`, `revoke_local_grant`, `revise_local_profile` and `explain_local_profile` use the same arguments/domain rules as the offline functions except for the root. Startup performs the full read-only native/history/integrity admission checks before opening one existing-only writable connection with verified connection policy. That connection and root authority remain owned while idle and between requests. Full scans run at startup/reopen; each request executes its typed operation and returns copied results after its statement or transaction acknowledgement. Only explicit offline preparation/provisioning can initialize or upgrade a database; shut down the installation before offline administration.

Queue capacity bounds waiting requests, excluding one executing operation and a reserved shutdown slot. Admission happens when a request future is polled. `RequestError::Busy` means no admission; retry with application backpressure. Dropping an unpolled request has no effects. Cancelling after admission cannot cancel SQL or cleanup and may discard a committed result. `Unavailable` never proves that no commit occurred: inspect or retry the same key/tuple and contents. Revision-checked policy clear requires inspection after unknown output; never automatically advance its expected revision. Domain errors are wrapped in `Operation`; fixed diagnostics retain no paths, keys, SQL or raw error sources.

`owner.shutdown().await` stops admission, drains accepted FIFO work on normal shutdown and acknowledges final native connection closure and the shared owner's resource/guard decision. Cloned clients cannot keep ownership alive afterward. Owner Drop signals the same cleanup without awaiting it; dropping an unpolled/cancelled shutdown future still signals cleanup. This acknowledges database/lock cleanup, not an operating-system thread join or successful completion of every request. Commit/rollback uncertainty, an unexpectedly active transaction or native worker loss retires the affected connection. Later queued work runs only after acknowledged close and successful replacement with verified connection policy under the same root authority. Ordinary domain failures with acknowledged rollback keep the current connection. Failed establishment, unconfirmed closure or panic retain the existing fail-closed authority policy; queued delivery then fails unavailable. Never delete locks or SQLite sidecars to recover.

The store's authority/profile interface authenticates no caller. A grant check or profile explanation remains an observation, not permission for a later effect. [Local password credentials and sessions](../credentials/README.md) use private typed store commands for current verifiers, checked revisions and session records; passwords never enter SQLite or a generic public query interface. Password hashing/verifying stays outside the actor, followed by active-revision confirmation. Acquisition source storage is described below; broader provider credential references, catalogue repositories and durable effect-time authorization remain separate work.

See [runtime tests](../../tests/README.md) for native, lifecycle, public preparation and transactional recovery fixtures.

Private typed session commands persist immutable authenticated bindings, enforce bounded retention and check current credential generations through the same owned connection and immediate transactions. See [native session semantics](../credentials/README.md#native-authenticated-sessions). No public generic SessionStore, JSON payload store or session-ID query interface is exposed.

## Durable HTTP acquisition

The [acquisition component](acquisitions/README.md) persists scoped requests, encrypted source material, replay/conflicts and cancellation. `claim_http_acquisition` commits one authorized due attempt and its slot/maximum-byte reservations before returning the owned source. Lease renewal and bounded reconciliation retain uncertain work across expiry, clock rollback and store-owner replacement. Claims start no transfers. The [native content adapter](../content/README.md) provides storage and completion using private verified evidence; its handles borrow the installation owner. The [HTTP source](../sources/http/README.md) reloads the exact current intent through this owner before connecting and streams bytes through the native adapter. Explicit streaming cleanup uses the native intent/confirmation boundary described below. Automatic dispatch remains separate work.

Migration8 adds storage identities, immutable blobs, verified locations, library assets, durable stage plans and bound acquisition results. A successful native result transaction inserts one logical asset, records its location/result, completes the exact core attempt and releases its reservations together. Physical publication precedes that transaction; an interrupted or uncertain result is reconciled by verifying actual bytes against the original prepared plan. SQL transactions do not make filesystem operations atomic.

Migration9 tracks immutable stopped-attempt receipts and conservative retained temporary-byte charges. [Partial reconciliation](../content/README.md#stopped-partials-and-explicit-retry) owns native exclusion and explicit retry; persistence never accepts a public caller-supplied stopped/success flag. Active slots are released by the exact transaction, while retained bytes remain in the claim ceiling. Migration10 adds immutable explicit cleanup intents and confirmations. Native namespace-removal proof releases the matching retained charge once; startup accounting sums receipts without confirmations. General storage quota policy remains separate work.
