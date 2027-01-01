# Core integration tests

Tests of the core package's public rule interfaces:

- `authority.rs`: complete-match/operator decisions, cross-scope denial and unrelated/duplicate grants.
- `profiles.rs`: inheritance versus override, invalid input, exact errors and integer boundaries, including every requested `u16` value against one ceiling.
- `discovery_policy.rs`: exact per-field defaults/named/group/subscription/operation origins, atomic backfill replacement, current independent selection/admission bounds, zero ceilings, inclusive/maximal values, missing/cyclic/duplicate ancestry, bounded depth/packets and input-order independence through the shared walker.
- `profile_inheritance.rs`: exact parent revisions, omission/default/group/operation precedence, current ceilings, cycles, bounded depth/packets, duplicate/missing revisions and input-order independence through the real pure resolver.
- `jobs.rs`: durable attempt, retry, cancellation and uncertainty invariants.
- `calendar_planning.rs`: explicit civil-resolution choices, bounded empty pages, fold-part continuation, finite cutoffs, coalescing, changed rules/definitions and original-position validation. Synthetic resolutions exercise core policy; actual IANA conversion belongs to runtime tests.
- `calendar_checkpoints.rs`: explicit version1 restart state, preserved original cutoff/fold part/boundary, bounded forward/latest progress without rescanning skipped slots, exact rules/definitions and inconsistent-state refusal. These are trusted metadata restoration rules, not a database commit or proof of searched history.

Run the package integration tests and rustdoc examples using the commands in the package README. These do not establish authentication, persistence or runtime support.
