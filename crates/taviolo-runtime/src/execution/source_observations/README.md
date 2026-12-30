# Finite native source observation

The parent `SourceObservationContext` borrows the native caller's reusable
runtime, existing `StoreOwner` and existing `HttpSourceOwner`. The typed feed,
OPDS2 and OPDS 1.2 methods consume one bounded live due page in Observe mode.
They use the original current-claim SDK and positively joined source consumers.
This adds no queue, scheduler, worker, clock policy or private input format.

Each row produces its original observed, deferred, claim-failed or execution-failed
outcome. Resolved claim material is dropped before observation; it is never part
of the page report. Feed eligibility remains an explicit caller function. JSON
and XML document custody does not imply publication eligibility or media capture.

A complete page retains the existing typed cursor. A halted partial page has no
continuation: inspect and reconcile the original outcomes before restarting,
rather than advancing past unattempted rows. Deferred rows can become eligible
later and require a restarted live traversal. The page is not a snapshot or an
execution permit.

Admission is stopped pessimistically during each possibly committing claim.
Only a definitive deferral or successful joined observation reopens this
instance for its next row. A failed call or callback unwind retains that stop.
The explicit `stop` method closes future admission between synchronous calls;
it is not cancellation, physical-stop evidence or permission to release a lease.
In-flight cancellation, positive shutdown and recovery remain with the original
source and store owners. The caller keeps all three borrowed capabilities alive
through the final context use.

## One explicit original occurrence

`plan_and_observe_feed`, `plan_and_observe_opds2` and
`plan_and_observe_opds12` accept the existing explicit anchored planning input.
They plan at most one occurrence and select only its original run, even when an
unrelated earlier run is ready. `None` means no due plan and performs no read.
`Some` retains the acknowledged typed plan alongside its subsequent outcome:
`Attempted` contains the original observed, deferred or failed event; `Replayed`
contains the retained receipt of an already completed original without another
request, claim, eligibility callback or admission charge.

Planning and observation remain separate effects. An acknowledged plan survives
fresh bounds refusal or execution failure in the returned result. A missing plan
acknowledgement or callback unwind leaves this instance stopped; inspect and
reconcile the exact original input before continuing. A fresh context may resume
an acknowledged original that was never dispatched. Capacity deferral preserves
the existing live lease and the unclaimed original, and does not halt the context.
No method retires uncertain ownership or silently advances to another occurrence.

Receipt identity, original configuration and HTTP evidence remain original.
Cycle metadata reflects current canonical charges: a receipt replay after later
explicit media admission can report a higher admitted count than the earlier
snapshot. This is neither a new request nor a new charge. Feed eligibility stays
explicit, and JSON/XML custody still grants no media capture authority. Source
and store shutdown remain with the borrowed owners.
