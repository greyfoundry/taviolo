# Subscriptions

Owns recurring interests, discovery cursors, backfill and seen/eligible history.

`CycleBudget` is the dependency-free logical-item admission rule for one discovery cycle. A cycle has a caller-validated identity, frozen positive item limit, consumed count and explicit closure. Six distinct new items with limit4 admit four. Each new logical item consumes one charge; members, representations and retries are not independently charged items.

Restoration validates and preserves the recorded count and closure. Exhaustion/closure reject new admission without mutation; closing is idempotent and never refunds a charge or proves discovery complete. A receipt for the same cycle and an already charged ordinal can be replayed without mutation even after exhaustion/closure. No retry, cancellation or unknown outcome refunds an earlier charge. New identities, not restoration, establish new budgets.

Receipts are internal charge metadata, not logical-item identity, authentication, job receipts or effect permission. Runtime must bind each exact item/input to the original receipt, validate current grants/limits and commit the item/job/budget transition atomically through the existing owner. This module contains no deduplication registry, IO, timer, source adapter or scheduler. Snapshot roundtrips here prove pure state preservation, not database restart or concurrent transaction behavior.

The runtime now persists scoped cycles and item/job charges with this rule through its single owned HTTP admission transaction. Discovery history/cursors, interval/calendar/catch-up and first backfill, source identity, filtering, typed profile snapshots and automatic recurring acquisition remain integration work. Discovery is not acquisition completion.
