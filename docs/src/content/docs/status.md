---
title: Development status
description: A factual separation of implemented repository capabilities, planned application behaviour and unverified support.
---

Taviolo is in **foundation development**. There is no released content application, installer or supported deployment package.

## Implemented

- [Persistent source cooldowns](/taviolo/decisions/persistent-source-cooldowns) retain scoped HTTP feedback across restart, defer claims and actual connections, and provide bounded local inspection with revision-checked clear. They preserve leases, partials and charges. Automatic retries and measured adaptive workers remain separate work.

- [Native content commands](/taviolo/decisions/native-content-commands) accept one private piped HTTP(S) URL, commit keyed intent and execute only that job through joined workers. Explicit download grants, safe admitted IDs, source-offline replay/read/verification, bounded prepared-result recovery and explicit stopped-partial retry policy use the same authority. Recovery preserves partial bytes and conservative charges, checks actual outcomes and starts no network work by itself. It is a local operator path; content listener/client composition and adaptive scheduling remain separate work.

- [Bounded acquisition selection](/taviolo/decisions/bounded-acquisition-selection) checks a finite ready-work sweep before consuming attempts. Host and byte constraints defer work without reserving it; per-record failures advance the cursor, while global key/storage failures remain errors. Source identities remain private and the same database authority commits at most one claim per call. The [joined execution run](/taviolo/decisions/joined-http-execution) consumes this boundary with fixed reusable native workers, independent lease renewal, bounded observations and actual stop/drain/join. Partial failures retain their bytes and reservations. Subscription orchestration and measured adaptive scaling remain subsequent work.

- Public monorepo with documented ownership boundaries.
- Repeatable repository checks, lint and tests.
- Original code and documentation under Apache 2.0, with Greyfoundry/original-source attribution in the project's notice and explicit contribution terms. Third-party licences remain separate.
- GitHub Actions validation, workflow-security auditing, dependency review and CodeQL for Rust, JavaScript and Actions sources.
- Dependency update configuration and vulnerability reporting guidance.
- This independent Astro/Starlight documentation application, with local static search and light/dark navigation.
- A dependency-free Rust core library with scoped-grant matching, parallelism-ceiling validation and fenced job-transition rules, plus integration tests and rustdoc examples.
- Independent wire DTOs and a deterministic OpenAPI 3.1 component snapshot; browser-session routes are implemented and content endpoints remain future work.
- A runtime state-directory ownership guard for cooperating processes in a trusted, stable local directory, with cross-process tests and compile-fail lifetime/Clone examples.
- Bounded synchronous SQLite preparation: audited bundled native identity/connection settings, read-only format/history admission, immutable transactional migrations, integrity checks and acknowledged connection closure under that same authority.
- Strict bootstrap configuration validation: bounded versioned JSON, absolute state root, nonzero parallelism ceiling and redacted diagnostics, without filesystem, database or network effects.
- Bounded reader/regular-file configuration loading and explicit offline `check-config`/`prepare-state` commands, with native path handling, safe exits and parent-bounded process fixtures.
- Trusted-local authority records: atomic keyed principal/library/read-grant provisioning, fresh exact checks and revoke, plus offline `provision-local-scope`. Same-key retries preserve IDs without restoring revoked grants; these records do not authenticate callers.
- Immutable library-scoped parallelism revisions through bounded runtime APIs and offline `revise-local-profile`/`explain-local-profile`, with exact-target retry after later edits and explanations against a current operator ceiling/explicit replacement. These operations require current prepared state and do not initialize or migrate it.
- An installation-owned local store with bounded typed asynchronous clients. It audits current state once at startup, retains one connection and root ownership while idle, acknowledges operation transactions and drains accepted work before final native closure at shutdown. Caller cancellation does not cancel admitted cleanup; uncertain transactions retire the connection before queued work continues.
- Local password credentials through `CredentialService`: maintained password hashing/verification outside SQLite, checked active revisions after verification, reset/revoke/re-enable and redacted owned secret inputs. Offline set/revoke/inspect commands use bounded piped stdin without password arguments. Explicit preparation preserves earlier state/history; no default account or password is created.
- Native authenticated sessions, secure browser route mapping and explicit bounded TLS library hosting. Server CLI composition remains future work.
- Durable scoped HTTP acquisition admission, exact replay/conflicts and core-policy cancellation through the same store. Migration6 preserves prior state. Source addresses use [scoped encrypted material](/taviolo/decisions/acquisition-input-storage) and an owned local key; reads and ready cancellation remain usable after key loss. These are trusted local APIs and do not start downloads.
- Persistent HTTP attempt claims and leases with current scoped grants, bounded selection, and slot/maximum-byte reservations. Renewal observes cancellation; expired, interrupted or prior-owner work moves to reconciliation with its reservations retained. Migration7 preserves existing source material and intents.
- [Native verified content](/taviolo/decisions/native-verified-content) stores bytes through bounded owner-borrowing writers, readback verification and publication without overwriting. Current scoped offline reads, physical deduplication and prepared-result recovery use the same authoritative store. Migration8 preserves existing claims, counters and encrypted inputs.

- [Native HTTP acquisition](/taviolo/decisions/native-http-source) streams actual HTTP/HTTPS bytes into that storage with one joined asynchronous worker, bounded reads, destination policy and normal TLS verification. Current original intent, lease and grants remain owned by the same store.

- [Native partial recovery](/taviolo/decisions/native-partial-recovery) explicitly reconciles stopped attempts and requests fenced retries while preserving partial bytes and their conservative charge. Migration9 separates retained bytes from active slots and preserves prior state. Same-attempt native work is excluded, unrelated work can continue and exact replay returns the historical outcome. [Explicit cleanup](/taviolo/decisions/native-partial-cleanup) records deletion intent and confirms namespace removal before releasing a retained reservation once. Migration10 preserves prior receipts and state. Subscription orchestration, range resume and total storage quotas remain subsequent work.

The [contributor guide](/taviolo/developers/contributing) lists the real commands. Runtime fixtures cover filesystem ownership, native SQLite contracts, public preparation, refusal/recovery paths and fail-closed lifetime handling. Repository and documentation tests do not establish runtime or platform support. The Windows file-symlink fixture requires a separate explicit CI invocation, not just a passing default suite.

Preparation returns copied observations, not a live connection or pool. Unconfirmed establishment/closure or worker unwind can retain authority until process exit; restart rather than deleting state files. SQLx 0.9.1 uses compatible `libsqlite3-sys` 0.40.0 with bundled SQLite 3.54.1, not the incompatible newer 0.41.0 native line. These checks are not power-loss, backup/restore or supported-platform certification.

- Native authenticated sessions through `SessionService`: persisted login/restore/logout, absolute expiry, current credential-generation and scoped-grant checks. Stale requests cannot recreate logged-out sessions; bounded maintenance preserves active sessions. Preparation preserves existing credentials/history. Browser/TLS mapping is implemented separately; device/API authentication remains separate work.

- Browser session HTTP mapping through `BrowserAuth`: discovery/login/status/logout consume native sessions with explicit origin/authority/secure-cookie policy, global admission, bounded body reads and fixed error metadata. Actual router tests cover the in-process mapping; real-browser enforcement remains a separate gate.

- Native TLS hosting through `BrowserServer` and `TlsIdentity`: bounded explicit certificate/key loading, maintained Rustls safe defaults, numeric binding and owned bounded HTTP/1.1 connections with handshake/header/request/drain deadlines. Actual TCP tests use normal trust/hostname verification and native session routes; shutdown closes networking before separate native-store cleanup. Server CLI/configuration, certificate renewal/deployment profiles and real-browser qualification remain open.

- Canonical catalogue metadata through the existing native StoreClient: exact scoped provider-native identities from matching channel/playlist sources share one logical item and mapping, with separate immutable source provenance. Database20 preserves earlier native/profile/source/page/charge history. Exact retries, atomic rollback, dropped replies and owned process recovery retain original IDs. Registration times are metadata, not publication, custody or completion; recurring-interest/pending-item admission remains integration work.

- Durable native recurring-interest desired revisions: separate scoped identities can follow one stable source independently, selecting exact named profiles and stored subscription discovery overrides. The existing resolver explains fresh defaults/group/operation layers, field origins and independent bounds. Native database21 preserves earlier history; exact receipts survive later heads, dropped replies and owned process recovery. Administrative enable/disable does not pause or cancel old jobs; pending/admission/dispatch integration remains open.

- Immutable discovery-family cycle policy snapshots through the existing native acquisition transaction: exact interest/profile, complete context, actual fields/origins/lineage and source pin survive later heads, disable and closure. Explicit recurring versus one-time initial-backfill budget must fit an empty cycle. Database22 preserves prior history; reserved cycles reject legacy partial page/admission writes before key access. Actual compound pending/admission and recurring dispatch remain integration work.

## Design direction, not working features

The Rust modular monolith, native/managed/external providers, durable execution, a live SQLite execution kernel, library management, self-hosted delivery and device synchronisation are architectural direction.

Beyond the implemented core rules, wire DTOs, owned state, acquisition admission/leases, native storage/HTTP acquisition, password/session/browser/TLS adapters, bootstrap loading and offline commands, reserved Rust/client directories contain ownership READMEs. Stored exact-parent parallelism inheritance and current-ceiling explanation are available through the native SDK/CLI. A pure typed discovery-family resolver now explains cadence, recurring limits, atomic initial-backfill intent and observation-order preferences through the same bounded ancestry, with separate group/subscription/operation origins and fresh independent selection/admission bounds; its native SDK now stores schema3 composite desired revisions and explains exact mixed-version ancestry through the existing owner, with fresh discovery bounds, per-field origins and an explicit existing-semantics parallelism facet. Historical receipts survive later heads and native process kills; older scalar/sparse APIs retain explicit composite refusal. Composite CLI, recurring-interest pending/admission integration and effects remain integration work. Scoped logical-item discovery-cycle budgets and atomic HTTP item admission are available through the trusted local SDK and offline native commands; exact replay and owner restart preserve consumed charges. Exact anchored interval revisions and occurrence-to-cycle bindings are available through the native SDK, including atomic progress and original receipt replay. Offline policy-revision/exact-inspection/next-occurrence commands now expose explicit anchored All/Latest policy and exact predecessor/cutoff recovery with current grants; they commit at most one empty cycle and start no timer or transfer. Exact scoped stable provider identities and separately revisioned mutable aliases are available through the trusted native SDK; rebinding preserves old identities and observations. Stable identity registration, exact lookup and inspection also have offline native commands, with bounded piped identity input, current grants and safe metadata after acknowledged owner closure. Exact alias revision, current resolution and historical inspection also have offline operator consumers, preserving original receipts, explicit unbinding and stable targets under current grants. A stable source and exact optional alias observation can be pinned immutably before cycle admission, including for an empty interval cycle. Offline native binding/inspection commands now expose that same SDK selection with no stdin reads, current grants and original-tuple recovery after admission or closure; they do not change charges or interval positions. Bounded immutable page observations and local receipt progress are available through the native SDK, with eligibility history separate from current original admission charges. Offline record/history/head commands now consume those same bounded observations with strict piped input, metadata NoRead, current grants and original-tuple recovery; safe output keeps seen, eligibility and original admission counts distinct. Provider continuation, pending interest history, wire resources and automatic interval/calendar dispatch remain integration work. Device/API authentication, other typed profile families/presets and full execution/resource enforcement remain future work. Database-local IDs do not establish safe restore/cloning or authorize later effects from a past permission check or explanation. File loaders require operator-controlled sources and provide no atomic snapshot/I/O deadline. The state guard does not certify permissions, network filesystems or database durability. Automatic acquisition dispatch, managed components, deployed application services and device integrations remain subsequent implementation.

## Still evidence-gated

- Desktop framework choice and actual accessibility on supported platforms.
- Exact engine/runtime packaging, licences, provenance and update/rollback behaviour.
- Clean-machine and complete offline installation.
- Native BitTorrent versus managed or external transfer providers.
- Process/network containment, crash recovery, storage durability and physical-device offline behaviour.

There is no supported-platform or integration-compatibility matrix yet. A successful documentation build does not establish one.

## Architecture-complete is not feature-complete

**Specified** means ownership and guarantees have been described. **Implemented** means executable behaviour exists. **Verified** means named checks actually passed for a stated scope.

A feature is complete only when its advertised behaviour is implemented and verified. An ADR, dependency name or compiling skeleton does not make that true.

## Documentation stream

Only `main` development documentation exists. There are no archived release versions or stable API references to select. See [versions and compatibility](/taviolo/documentation/versioning).

The source is [greyfoundry/taviolo](https://github.com/greyfoundry/taviolo). Deployed builds include their source revision in page metadata; edit links target the current development source.
