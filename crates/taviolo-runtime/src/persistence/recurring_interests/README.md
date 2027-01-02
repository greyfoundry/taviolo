# Recurring interest preferences

`preferences.rs` extends desired history through the existing interest owner and
held transaction. Payload kind 2 retains a whole interval or civil cadence,
omitted inheritance, explicit disabled backfill and exact profile references.
Current operator bounds, adopted timezone rules and effect permission are separate.

The existing concrete interval APIs retain their input and context shapes. Their
identical historical retries remain recoverable after later kind-2 revisions;
fresh lower-kind edits and reads of kind 2 are refused. Calendar-capable inspection
lifts original kind-1 fields while reporting their original payload identity.
Explanations use the existing bounded profile loader and core resolver, with the
stored patch as the subscription layer and copied current conditions and origins.

These records create no schedule, source request, worker, timer or acquisition.
Schedule and source adoption require their own explicit integration. All calls
retain current principal/library grants and operator permission checks.

`preference_transaction_tests.rs` runs append and explanation inside the caller's
existing held transaction, then verifies rollback preserves all 127 original
table projections and the old head. No nested owner or independent transaction
is introduced.
