---
title: "ADR: Bounded acquisition admission sweeps"
description: Select useful eligible work before consuming an attempt, while preserving encrypted sources and one database authority.
---

**Status:** Accepted as a prerequisite for joined dispatch. **Date:** 27 December 2026.

Select and claim at most one request from a bounded, finite sweep. Leave constrained requests ready, expose the reason for deferral, and advance past individual invalid inputs. Preserve the existing source envelope, core attempt rules and sole database owner.

## Context and alternatives

The original claim operation selects the oldest authorized request whose maximum bytes fit. A dispatcher also needs to avoid filling all workers with requests for already busy hosts. Claiming those requests and waiting consumes execution slots before useful work can start. A permanently invalid source can also prevent progress if every poll selects the same head record.

A plaintext host index was rejected because source addresses currently live only in encrypted input. A separate job queue would duplicate domain ownership. Scanning all jobs into memory or allocating an actor per queued request would violate resource bounds. The selected approach extends the existing claim transaction with bounded selection and an opaque cursor; the original claim API retains its behavior.

## Decision and ownership

`StoreClient::select_http_acquisition(operator_permits, HttpClaimWindow)` runs through the same bounded actor and `BEGIN IMMEDIATE` transaction. The window supplies trusted slot/aggregate-byte ceilings, lease duration, a scan limit and up to 256 temporarily excluded original-host handles. Each call examines at most 255 candidate records and commits at most one claim. A skipped candidate consumes no attempt or reservation.

`SourceHost` is a redacted, owned in-memory grouping derived from the maintained URL parser. It groups an original host across schemes, ports, userinfo, paths and queries; domains use the parser's canonical representation and a single trailing-dot normalization, while numeric addresses use canonical IP representation. Owned host strings are cleared on drop; parser, allocator and OS copies are outside that guarantee. No host or URL index, logging label or new table is added.

This is a trusted dispatcher's admission hint, not universal per-domain enforcement, DNS-alias identity, registrable-domain grouping or a redirect destination limit. Other privileged callers supply their own ceilings. Network destination policy remains at the actual connection boundary. The future joined dispatcher must own its admission decisions and physical resources consistently.

Selection checks global active slots and active plus retained maximum-byte reservations. Slot or byte pressure returns an explicit reason without reading a source or claiming work. Each candidate receives a fresh original principal/library grant check. Oversized candidates and excluded hosts are reported as deferrals. A record-specific integrity, source or permission failure is returned with its job ID; it remains unchanged and inspectable/cancellable under existing policy. Global key, state and storage failures remain operation errors. No invalid input is silently marked successful, failed or retried.

The first call snapshots the maximum existing job ID, eligibility time and execution incarnation. Continuations seek after `(not_before, id)` within that fixed frontier and use the earlier of current time and the captured eligibility time. New arrivals cannot extend that sweep indefinitely. A completed sweep clears the cursor; a new sweep revisits previously deferred or changed work. Another incarnation's cursor is rejected. Pagination is not authentication or a business-recovery receipt, and changed earlier deadlines can wait for the next sweep.

The shared claim helper preserves original core validation, generation consumption, lease/run fencing, affected-row checks and transaction commit before handoff. Admitted work may outlive its waiter: a lost reply can leave a committed claim. Native stopped/prepared recovery remains the only way to reconcile its physical outcome. No worker is started by selection.

## Evidence and limits

**Upstream facts:** SQLite documents [row-value scrolling](https://www.sqlite.org/rowvalue.html) and [query-plan diagnostics](https://www.sqlite.org/eqp.html). SQLx documents [safe SQL strings](https://docs.rs/sqlx/0.9.1/sqlx/struct.AssertSqlSafe.html), and the [URL parser](https://docs.rs/url/2.5.9/url/struct.Url.html) supplies host parsing. Sources accessed 27 December 2026. Production queries use static SQL and bound values. Only the test diagnostic prefixes the trusted static statement for `EXPLAIN`; its output is not a production API contract.

**Repository evidence:** tests cover canonical/redacted host groups, bounded progress, retained-byte and slot pressure, concurrent claims, invalid inputs, lost replies, real transaction failure/ignored writes, clock bounds, incompatible cursors, cancellation/revocation and earlier-deadline arrivals during a saved sweep. An owned child is killed and reaped after claim commit, then reservation retention and explicit recovery are checked without its source key. A synthetic 50,000-row invalid-input fixture returns bounded packets without handing off sources or consuming attempts. The actual pinned SQLite query uses the existing due index without a temporary sort.

These are functional and structural observations, not a 50,000-subscription capacity guarantee, throughput/RSS benchmark or constant-time database-work claim. `LIMIT` bounds returned candidates; index filtering, audits, grants and source validation still cost work. Finite sweeps do not prove weighted fairness, starvation freedom for large requests, real per-host connection limits, retry scheduling or adaptive scaling. Those require the joined executor and repeated useful-work measurements under resource pressure.

## Consequences, rollback and next work

The dispatcher can distinguish useful eligible work from host/byte pressure without reserving blocked jobs or exposing source metadata. Invalid records need explicit inspection/cancellation; continuously retrying them in a hot loop is not a recovery policy. The caller must advance or reset the cursor deliberately and preserve existing unknown-outcome reservations.

There is no schema, dependency or runtime change; migrations 1–10 and existing source material remain unchanged. Reverting this API does not undo claims it already committed. Drain/reconcile them through the existing native lifecycle before changing execution ownership.

[Joined HTTP execution](/taviolo/decisions/joined-http-execution) now composes this boundary with reusable bounded native workers, responsive lease renewal and shutdown. Next establish source/rate policy and compare fixed limits with measured resource-aware scaling. Reconsider a persistent host index only with a reviewed secrecy/migration need, and reconsider fairness policy against measured mixed workloads. [Rust remains the production runtime](/taviolo/decisions/runtime-and-coordination); this selection boundary does not justify a second scheduler or BEAM adoption.

## Source policy follow-up

The later [persistent source cooldown decision](/taviolo/decisions/persistent-source-cooldowns) adds schema11 response receipts, scoped host/job restrictions and checked local administration through the existing store. Its enforcement preserves long delays beyond the bounded HTTP error diagnostic and defers claims and actual connections. Earlier statements here deferring persistence describe this decision's original scope. Automatic retry, measured adaptive scaling and unattended hosting remain separate work. Schema11 requires its own upgrade/rollback boundary; do not downgrade an upgraded installation with an older manifest.
