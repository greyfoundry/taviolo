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
