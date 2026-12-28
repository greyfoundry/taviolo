# Subscriptions

Owns recurring interests, discovery cursors, backfill and seen/eligible history.

`CycleBudget` is the dependency-free logical-item admission rule for one discovery cycle. A cycle has a caller-validated identity, frozen positive item limit, consumed count and explicit closure. Six distinct new items with limit4 admit four. Each new logical item consumes one charge; members, representations and retries are not independently charged items.

Restoration validates and preserves the recorded count and closure. Exhaustion/closure reject new admission without mutation; closing is idempotent and never refunds a charge or proves discovery complete. A receipt for the same cycle and an already charged ordinal can be replayed without mutation even after exhaustion/closure. No retry, cancellation or unknown outcome refunds an earlier charge. New identities, not restoration, establish new budgets.

Receipts are internal charge metadata, not logical-item identity, authentication, job receipts or effect permission. Runtime must bind each exact item/input to the original receipt, validate current grants/limits and commit the item/job/budget transition atomically through the existing owner. This module contains no deduplication registry, IO, timer, source adapter or scheduler. Snapshot roundtrips here prove pure state preservation, not database restart or concurrent transaction behavior.

The runtime persists scoped cycles and item/job charges with this rule through its single owned HTTP admission transaction. Its trusted SDK also persists exact anchored interval revisions/occurrences, stable provider identities with separate alias history, immutable cycle-source provenance selected before admission, and bounded immutable page observations joined to current original admission charges. Provider discovery/continuation, pending interest history, calendar rules, first backfill, filtering, effective profile adoption and automatic recurring acquisition remain integration work. Discovery is not acquisition completion.

## Anchored interval planning

`intervals` supplies pure typed schedule revisions, last committed positions and bounded due pages. Tick0 is the original nonnegative anchor; later ticks add the fixed positive interval, never completion time. Explicit `All` catch-up retains missed occurrences in pages of at most255; `Latest` selects the latest due tick and reports the exact omitted count. There is no implicit deployment default.

Each opaque continuation captures the same schedule body/revision and upper due tick, so a later clock cannot extend one sweep. Repeat previews/continuations deterministically before committing. Clock rollback cannot rewind a valid prior position or refill work. Changed revisions, inconsistent positions, negative time and unrepresentable arithmetic reject explicitly; a continuation also rejects changed schedule contents under a reused identity.

Pages are observations, not committed receipts or permission. Runtime must atomically bind each exact subscription/schedule-revision/tick to its original durable cycle and planning position under current grants/configuration. Reading a page does not authorize advancing history. This module reads no clock, creates no timer/thread and uses no IO or dependencies. It does not supply subscription persistence, calendar/timezone rules, discovery completeness, source identity/history/backfill or automatic recurring acquisition. The runtime supplies the current scoped source/page metadata and exact anchored occurrence/cycle receipts; provider continuation/backfill, recurring-interest adoption and the remaining calendar/automatic-discovery behavior still require integration.
