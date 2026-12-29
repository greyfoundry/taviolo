# Supplied OPDS 1.2 custody contracts

`contracts.rs` checks all eight pinned XML limits, exact configuration/base/original-byte retries, native revision domains and the 4 MiB/part boundaries. The parent test reconstructs a whole original document after later heads and cold reopen, preserving inherited namespaces/bases, original entries, extensions, continuation and observed document kinds without starting capture.

`identity.rs` checks ordinary current scopes and independent stable-source histories. `metadata.rs` keeps keyless metadata separate from explicit original-key resolution and enforces current grants. `native.rs` checks immutable complete companions, ignored/refused writes and uncertain commits. `recovery.rs` invokes its owned ignored child, waits under the unchanged20-second readiness deadline, then kills and reaps it before cold exact retries. All material and state are synthetic disposable fixtures; no provider or production endpoint is accessed.
