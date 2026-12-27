---
title: "ADR: One-target native content commands"
description: Private URL input, target-only execution, offline content verification and explicit recovery through the existing Rust authority.
---

**Status:** Accepted for local operator commands. **Date:** 27 December 2026.

## Context and decision

The CLI previously administered state, scopes, profiles and credentials. Native HTTP/storage and joined execution existed independently. A fetch presented as one request must not consume an older queued job or silently grant itself write authority.

Compose the existing runtime through explicit download grant/revoke, `fetch-http`, `inspect-http`, `verify-asset`, `read-asset`, `recover-http-partials`, `retry-http-partials` and `recover-prepared-assets`. The thin CLI adds no database access or second domain/scheduler authority. It opens one installation owner per command, completes owned effects and checks acknowledged closure before success. Local OS administration is distinct from remote authentication; no incoming listener is added.

One bounded private URL line enters through piped stdin. Native OS paths and canonical numeric/key grammar remain explicit. Fetch uses stable principal/library/key input, immutable file/attempt bounds, one native context and a configured aggregate temporary reservation ceiling. It prints/flushes a safe admitted ID before effects. Failed initial output leaves a ready request and starts no transfer.

The selector adds an explicit one-job mode using static primary-key SQL and the existing grant/headroom/core claim transaction. The global indexed finite-sweep query is unchanged. One-job execution returns after that attempt or explicit unavailability; it never falls back to other jobs. Completed replay verifies the original stored copy without connecting. Active, reconciling, cancelled or failed replay requires explicit recovery; source errors do not cause new attempts or keys.

## Options and trade-offs

Using the global queue run directly would execute unrelated eligible work. Reimplementing claims in the CLI would duplicate transaction/fence ownership. Detached acquisition would lose reliable native lifetime and shutdown. Retain the existing kernel, add narrow target selection and reuse its joined one-context run instead.

A one-attempt command provides a useful native URL-to-offline-content path without pretending to be unattended source orchestration. It cannot promise subscription discovery, mixed-cost fairness, persistent host cooldowns, adaptive workers or total storage quotas. Those remain separate requirements before unattended multi-job hosting. An expired signed URL conflicts with its immutable original request; refresh/retry semantics need explicit future policy rather than a silent replacement.

## Authority, recovery and process control

Fetching never grants permission. Explicit local grant/revoke commands reuse current principal/library checks; asset access still requires catalogue authority. Source/pin/root/raw I/O are absent from command diagnostics. Default networking uses public HTTP on port 80 and HTTPS on port 443, maintained TLS and existing actual numeric-endpoint policy. A trusted exact origin/numeric pin is separate from untrusted source input; metadata/link-local and invalid TLS remain denied.

Negative transfer outcomes preserve jobs, bytes and conservative charges. `recover-http-partials` retires stopped prior-owner streaming attempts as failed. Explicit `retry-http-partials` requests a nonnegative UTC eligibility time through the existing stopped-outcome operation, checks current download grants and preserves cancellation/exhaustion rules. It starts no networking and retains partial charges. A later explicit fetch can execute the original eligible key/input; no historical Fail is silently changed into RetryAt and partial bytes are not resumed.

`recover-prepared-assets` separately verifies sealed/published prior effects and commits recovered content without source input or a new download grant. Catalogue reads retain their own authority checks. Corrupt or unsafe files remain blocked; an already verified identical final blob can recover matching content without trusting corrupted staged bytes. This privileged local recovery is not remote authentication or a streaming-retirement shortcut.

Recovery uses bounded job cursors and reports actual outcomes/blocks. A batch can commit before output fails; repetition can then return zero. Inspect original jobs or replay original completed fetch keys instead of inventing new intents. No recovery command deletes files, automatically retries sources or promises every requested retry becomes Ready. Unconfirmed closure follows the existing process-restart policy. An empty known-lease list cannot prove no unknown commit.

Offline verification detects corruption rather than redownloading. Binary reads require piped output, preverify before streaming and check final read integrity. Output can still be partial on write/concurrent-storage failure; callers must stage it and check exit status. No content is automatically executed or unrelated file overwritten.

Explicit process-signal opt-in uses pinned Tokio 1.55 signal streams: Unix SIGINT/SIGTERM and Windows CTRL-C/CTRL-BREAK. Listeners register before claims. Stop joins native and networking work before owner closure; a verified commit wins a completion/interrupt race. Handlers can remain process-wide after receiver drop, so embedders retain default external signal ownership. Native OS I/O can wedge; no timeout or detached task can certify termination.

## Evidence, dependencies and limits

The [Tokio Unix](https://docs.rs/tokio/1.55.0/tokio/signal/unix/index.html) and [Windows](https://docs.rs/tokio/1.55.0/tokio/signal/windows/index.html) APIs and exact pinned source were reviewed 27 December 2026. Enabling its existing signal feature adds locked `signal-hook-registry` 1.4.8 (MIT OR Apache-2.0); no language, service, native ABI version or development runtime is added. Database migrations 1–10 remain unchanged.

Fixtures exercise actual CLI fetch/hash/store, an older unrelated ready job, lost admission output, completed source-offline replay, corrupt offline/replayed content, explicit grants, foreign scope, byte bounds, HTTP 429 with Retry-After/no retry, truncation, process kill and explicit retained recovery. Input/terminal/grammar checks precede sensitive reads/state. A deterministic owned-child regression covers completion-channel closure racing with the terminal observation, preserving the wakeup instead of waiting for a renewal timer.

Recovery fixtures kill and reap real sealed/published child processes, verify recovered assets offline, preserve distinct corrupted bytes while advancing to later valid work, and inspect a committed result after lost output. Explicit retry tests preserve the same logical key and old partial through the next requested transfer, reject revoked grants and keep future or terminal outcomes from being silently rearmed. A CLI test-only edge reuses the existing pinned Tokio runtime; production dependencies and registry identities remain unchanged.

Unix additionally tests real process interruption and `/dev/full` output failure without modifying host disks. Actual Windows console events, download-volume exhaustion, hardware power loss, NAS and endurance remain separate qualification; typed stop/kill/recovery coverage does not establish those guarantees. There is still no supported release/installer or exposed content service.

## Rollback and next work

Stop/join active commands and inspect durable outcomes before removing integration. No database downgrade is needed. Removing CLI code does not undo committed jobs, grants, assets or retained partials.

Next complete source/rate policy and explicit retry/cleanup host operations, then unattended service/client composition under the remaining authentication gates. Measure useful fixed-work behavior and resource pressure before adaptive scheduling or another runtime. Preserve one Rust/SQLite authority and self-contained distribution; no production BEAM integration is implied.

## Source policy follow-up

The later [persistent source cooldown decision](/taviolo/decisions/persistent-source-cooldowns) adds schema11 response receipts, scoped host/job restrictions and checked local administration through the existing store. Its enforcement preserves long delays beyond the bounded HTTP error diagnostic and defers claims and actual connections. Earlier statements here deferring persistence describe this decision's original scope. Automatic retry, measured adaptive scaling and unattended hosting remain separate work. Schema11 requires its own upgrade/rollback boundary; do not downgrade an upgraded installation with an older manifest.
