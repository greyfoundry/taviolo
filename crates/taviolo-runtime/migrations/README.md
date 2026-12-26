# Runtime migrations

One embedded forward-only format history, applied under exclusive state-directory authority. `0001_database_identity.sql` sets application ID `1413568073` (`TAVI`); it creates no catalogue, installation incarnation or durable execution tables.

`0002_local_authority.sql` adds strict principal/library tables with positive non-reusing committed ID allocation, exact principal/library/action grants and permanent keyed provisioning receipts. Read-grant creation and its receipt share a transaction; retry cannot resurrect a revoked grant. Foreign keys restrict identity deletion while referenced. These are local authority records, not authentication credentials, catalogue content, profile revisions or an execution kernel.

SQLx `_sqlx_migrations` is the sole version/checksum ledger, not a second `user_version` history. The manifest is embedded without runtime directory reads or macros. Versions must be positive and strictly ordered; duplicate versions, reversible/down migrations and nontransactional directives are refused.

Migration SQL has an explicit LF checkout policy so embedded checksum bytes remain identical across platforms, including Windows checkouts with automatic CRLF conversion enabled. A disposable Git fixture verifies both actual migrations and detects conversion when that policy is removed.

Existing history is inspected read-only before write admission. Ledger admission matches the pinned SQLx definition after ASCII whitespace/case normalization with token separators retained, including constraints, and rejects extra ledger triggers/indexes. A type named `PRIMARYKEY` is not a `PRIMARY KEY` constraint. Driver updates must review this compatibility boundary. Dirty, missing, future or changed history is refused, never silently skipped or repaired.

Each migration and its essential ledger entry share a transaction. Earlier committed migrations remain if a later migration fails; post-commit timing bookkeeping can also fail after the migration committed. A later preparation validates committed history rather than blindly replaying it. Tests use private fixture histories to prove failure/rollback/reopen and corrected migration recovery through the same preparation path.

Never edit applied migration SQL or ledger checksums as an upgrade/repair strategy. No downgrade, restore procedure, operator-data deletion or power-loss guarantee is introduced.

Current database version is 2; bootstrap configuration stays version 1. Actual v1 stores upgrade without changing migration 1 bytes/history. Older manifests refuse version 2 rather than downgrading it. Never delete receipts or reset `sqlite_sequence` to manufacture an upgrade/retry.
