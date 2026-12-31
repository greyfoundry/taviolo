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

## Resume one known original handle

`observe_original_feed`, `observe_original_opds2` and `observe_original_opds12`
accept an existing typed run ID without the original planning recipe. They
inspect and select only that scoped original, never a ready page or another
occurrence. Missing handles return `None`; pending-drain records are refused.
Completed originals return `Replayed` with the retained receipt without another
claim or request. Other originals return their exact `Attempted` event through
the same current-claim and joined-observation paths as the page methods.

Stopped contexts and invalid retry times are refused before inspection. Current
SDK grants apply to inspection and claims. A metadata failure leaves this
instance stopped; a definitive missing result, mode refusal or capacity deferral
leaves it reusable. Claim/execution failures and callback unwind preserve the
existing conservative halt. Retrying does not retire a live lease or infer that
an uncertain request has physically stopped. The original owners still govern
closure and recovery. As with planning replay, receipt configuration/current
cycle metadata can reflect later canonical state without new HTTP or charges.
