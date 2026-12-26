# Jobs

Owns durable intent/attempt semantics, transitions, admission, cancellation and reconciliation rules.

The dependency-free `Job` policy implements due claims, finite attempt budgets, exact job/incarnation/generation fencing, cancellation requests and reconciliation-before-retry. Invalid snapshots/transitions leave existing state unchanged. Snapshot roundtrips preserve the attempt budget and active/unknown state.

The runtime must authenticate/authorize commands, persist each transition transactionally and obtain definitive effect-specific evidence before reporting a stopped outcome. Cancellation and lease/reply loss do not prove stop or free resources. Definitive completion survives a cancellation race; duplicate or stale observations cannot change a terminal/replaced attempt.

Database scheduling, idempotency records, leases, recovery, process supervision and physical resource ownership belong to runtime and are not implemented by this module. Generic job completion is separate from acquisition verification, seeding, delivery and device readiness. There is no production downloader or durable job store yet.
