# Scoped cycles and anchored intervals

This subcomponent shares the acquisition StoreOwner, its immediate transaction and the pure core's timing and logical-item policies. Local IDs and retry keys are installation-local selectors, not authenticated wire identities. Every operation still requires the current CreateJob grant and the trusted caller's operator decision. Metadata planning starts no transfer, source-key registration or timer.

## Exact policy revisions

`IntervalPolicy::new` freezes a nonnegative UTC-second anchor, positive period, explicit `IntervalCatchUp::{All,Latest}` choice and positive logical-item limit. `revise_interval_schedule` uses a scoped bounded key and exact expected revision: `0` creates revision `1`, and later edits append only after the expected head. Retrying the identical key/expected/body recovers the original revision even after later edits; a changed body conflicts. `inspect_interval_schedule` observes an exact revision's policy, last committed position and whether it is current.

Each revision has a separate position. Creating a revision does not replan, cancel or refund old work. Evaluating that revision is an explicit call and can select older anchored times if its chosen policy calls for them; source backfill/history and application-level adoption decisions remain separate integration. New planning refuses stale heads. Historical immutable receipts remain recoverable under current permission.

## One atomic occurrence

`plan_next_interval_cycle` takes an exact reference, expected previous position (or `None`) and explicit observed UTC cutoff. The existing core selects at most one occurrence. `All` takes the next anchored tick; `Latest` chooses the latest due tick and records the omitted count. These counts describe time occurrences, not discovered or missed source items. Clock rollback yields no due work without rewinding a valid position. Completion time never shifts the anchor.

The original occurrence, a fresh existing discovery cycle and the new position commit together. A derived bounded cycle key must not adopt an earlier manual cycle, even if its limit matches. The existing cycle remains the only logical-item counter; item admission, cancellation, closure and replay keep their current semantics. Selecting a later occurrence legitimately creates another cycle, while retrying an earlier occurrence never refills it.

The exact revision/previous/cutoff tuple is the retry identity. Retain it across uncertain output; a changed cutoff for the same predecessor conflicts. Replay resolves the original binding before testing new-head/current-position conditions, so it works after later progress or an explicit edit. The returned cycle metadata reflects its current count and closure. Fresh grant checks still apply. `None` means no due occurrence was committed, not that source discovery completed.

## Native acknowledgement and recovery

All statements use the same existing transaction/connection. Affected-row and stored-binding checks reject ignored writes before acknowledgement. The current position is checked against one indexed occurrence/core-policy/cycle binding, without walking all history. Errors return fixed classifications. Unknown commit/delivery outcomes require inspection or the identical retry; root ownership ends only after acknowledged native shutdown.

Database 15 appends four tables and binding constraints without changing SQL1–14 or the original native fixture. Explicit preparation upgrades the format; SDK operations require already current state. Older binaries refuse it. See [runtime fixtures](../../../../tests/README.md#durable-interval-occurrences) for preserved native data, real process recovery and platform checks.

These privileged local SDK operations supply no stable wire format, interval CLI commands, source identity/aliases/cursors, calendar/timezone rules, effective profile adoption or automatic dispatcher. They establish neither effect permission after return nor safe restore/cloning, physical-stop or hardware durability guarantees. The existing durable queue and executor remain the only work authority.
