# Runtime migrations

One embedded forward-only format history, applied under exclusive state-directory authority. `0001_database_identity.sql` sets application ID `1413568073` (`TAVI`); it creates no catalogue, installation incarnation or durable execution tables.

`0002_local_authority.sql` adds strict principal/library tables with positive non-reusing committed ID allocation, exact principal/library/action grants and permanent keyed provisioning receipts. Read-grant creation and its receipt share a transaction; retry cannot resurrect a revoked grant. Foreign keys restrict identity deletion while referenced. These are local authority records, not authentication credentials, catalogue content, profile revisions or an execution kernel.

`0003_local_profiles.sql` adds immutable library/key/revision chains containing schema-1 desired parallelism. Strict scalar/key bounds and a restrictive library foreign key apply. Triggers reject updates, deletes, replacement and nonsequential insertion. Retry resolves the addressed immutable snapshot before checking the latest head; neither a current operator ceiling nor an explicit explanation override is stored in that history.

SQLx `_sqlx_migrations` is the sole version/checksum ledger, not a second `user_version` history. The manifest is embedded without runtime directory reads or macros. Versions must be positive and strictly ordered; duplicate versions, reversible/down migrations and nontransactional directives are refused.

`0004_password_credentials.sql` adds one current scheme-1 password verifier per existing principal, with a unique reserved case-sensitive login binding and positive checked revision. Revocation clears the logical verifier; reset/re-enable advances the revision. Constraints/triggers reject binding reassignment, deletion, replacement and revision reset/gaps. The password service generates/verifies outside SQLite and confirms active revision after verification. No plaintext password, session record, default account or resource grant is added by this migration.

Migration SQL has an explicit LF checkout policy so embedded checksum bytes remain identical across platforms, including Windows checkouts with automatic CRLF conversion enabled. A disposable Git fixture verifies all actual migrations and detects conversion when that policy is removed.

Existing history is inspected read-only before write admission. Ledger admission matches the pinned SQLx definition after ASCII whitespace/case normalization with token separators retained, including constraints, and rejects extra ledger triggers/indexes. A type named `PRIMARYKEY` is not a `PRIMARY KEY` constraint. Driver updates must review this compatibility boundary. Dirty, missing, future or changed history is refused, never silently skipped or repaired.

Each migration and its essential ledger entry share a transaction. Earlier committed migrations remain if a later migration fails; post-commit timing bookkeeping can also fail after the migration committed. A later preparation validates committed history rather than blindly replaying it. Tests use private fixture histories to prove failure/rollback/reopen and corrected migration recovery through the same preparation path.

Never edit applied migration SQL or ledger checksums as an upgrade/repair strategy. No downgrade, restore procedure, operator-data deletion or power-loss guarantee is introduced.

Current database version is 7; bootstrap configuration and stored profile values each use their independent version 1. Actual v1/v2 stores upgrade without changing earlier migration bytes/history. Older manifests refuse unknown later versions rather than downgrading them. Profile reads/writes require current history and do not perform upgrades themselves. Never delete receipts or reset `sqlite_sequence` to manufacture an upgrade/retry.

Migration 5 adds immutable native authenticated session bindings with absolute expiry, retaining migrations 1-4 and existing credential records unchanged. Session operations require current prepared state; only explicit preparation migrates it.

Migration 6 adds acquisition key registration, scoped immutable request metadata/core job state, encrypted input envelopes and a trigger-maintained pending counter. Stable material identity and execution incarnation are separate. Prior credentials, sessions and migrations1-5 stay unchanged. Applying this migration creates no key file; first explicitly permitted acquisition admission initializes it under ownership. Admission/replay/cancel use the existing live store transaction/connection lifecycle. Claims, transfer execution, asset verification and retention remain subsequent work. See [acquisition admission](../src/persistence/acquisitions/README.md) for key recovery and boundary details.

Migration 7 adds fenced per-job HTTP attempt leases, an expiry index and trigger-maintained active-slot/maximum-byte counters. Generation and reservation must match the active job; immutable ownership and monotonic renewal are enforced. Expiration/restart recovery retains leases and moves work to reconciliation rather than freeing reservations or requeueing. Existing source ciphertext, key registration, intents and earlier checksums remain unchanged. No asset completion, physical-stop proof or downgrade is introduced.
