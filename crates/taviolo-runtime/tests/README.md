# Runtime integration tests

`http_job_admission.rs` exercises explicit bounded HTTP intents through normal
sessions over disposable owned state: exact retry at capacity, cold session and
intent restoration, current grant/logout enforcement, trusted host ceilings and
acknowledged owner closure. Sources are fixed synthetic inputs and are never
contacted by admission. `browser_host.rs` also exercises the admission composition
over verified owned TLS, restart, observation/cancellation and the explicit
foreground recipe. These contracts retain the existing host/resource boundaries;
they do not establish physical-device or full stable API compatibility.

`opds12_observations.rs` exercises the pure bounded supplied OPDS 1.2 adapter with owned XML metadata. Acquisition/navigation/standalone structure, original Atom identity and dates, ordered links, XML base inheritance, unresolved continuation, complete original extension records, private diagnostics and all eight independent ceilings are checked without requests, grants or native effects. Exact 4 MiB document, 65,536-event and 64 KiB decoded-text boundaries are ordinary tests. They do not qualify native OPDS 1.2 transport, admission, providers, media engines or a release.

`state_authority.rs` tests independent-handle and cross-process exclusion, graceful release, kill-and-reap release, canonical aliases, distinct directories, lock-file byte preservation, invalid paths and displayed-error privacy. Platform fixtures cover Unix file links/new-file mode and Windows junctions/delete sharing.

From the repository root, after fetching the pinned toolchain and locked graph:

```sh
cargo test -p taviolo-runtime --locked --offline
```

This also runs error-mapping unit tests and compile-fail examples for Clone and borrowed-root lifetimes. Constructed permission/unsupported errors test mapping, not actual denied-ACL or unsupported-filesystem behaviour.

A Unix-only unit regression duplicates the private file description to model inheritance between fork and exec. Normal guard destruction must release ownership even while that descriptor survives; closing the old descriptor must not release a subsequently acquired owner's lock. No clone or early-unlock API is exposed. Fail-closed owner-lifecycle fixtures still retain the guard without running its destructor.

## SQLite native contract

`sqlite_contract.rs` tests the actual bundled SQLite version/source identity, explicit connection settings across reopen, FTS5, disabled SQL extension loading and transactional SQLx migration/history behaviour:

```sh
cargo test -p taviolo-runtime --test sqlite_contract --locked --offline
```

Both cases are ordinary nonignored tests over disposable local databases. They audit the actual bundled binary independently of the preparation API below, not power-loss durability or platform certification.

## Bootstrap configuration

```sh
cargo test -p taviolo-runtime --test bootstrap_configuration --locked --offline
```

Twelve ordinary cases cover required versioned settings, exact values, no type coercion/defaults, duplicate/unknown-key rejection, malformed/trailing/UTF-8/deep input, native absolute paths, nonzero ceilings, exact byte bounds and value-free diagnostics. Parsing must neither create a missing state directory nor acquire authority/open SQLite in an existing one. These are parser tests, not file-loader, authentication or execution-limit tests.

## Bounded loading

```sh
cargo test -p taviolo-runtime --test bootstrap_loading --locked --offline
```

Ten portable cases cover actual consumption bounds, exact/oversized inputs, short/interrupted/failed reads, complete-prefix refusal after I/O error, validation delegation, read-only file handling and safe diagnostics. An additional Unix case follows an explicitly selected source symlink. These do not certify source permissions, atomic snapshots or I/O latency. The [offline command suite](../../taviolo/tests/README.md) adds the bounded Linux FIFO/native-filename fixtures through the actual binary.

## Owner lifecycle controller

The adjacent `persistence::sqlite` unit tests exercise a private owner-thread controller with injected open/close acknowledgements:

```sh
cargo test -p taviolo-runtime --lib persistence::sqlite::tests --locked --offline
```

Injected cases cover acquisition-before-open, an abandoned result receiver, confirmed release and fail-closed retention after open/close failure or unwind. Every attempted connection needs its own close acknowledgement; unconfirmed success is also rejected. Retained-lock cases run only in isolated children: parents observe the typed failure and contention while the child stays alive, then kill/reap it and reacquire.

The same controller hosts preparation, trusted-local authority and profile operations. Real-policy-error, committed-authority and committed-profile cases verify awaited SQLx closure/reacquisition, including an abandoned result receiver. Fake acknowledgements remain explicitly separate from those native operations.

## Public preparation and migrations

```sh
cargo test -p taviolo-runtime --test database_bootstrap --locked --offline
```

Sixteen ordinary bootstrap cases cover the report and real identity/ledger, idempotence/root aliases, preserved fixture rows, independent-process exclusion, refusal of foreign/malformed/dirty/future history, empty-ledger recovery, fixed error display, real failed-open retention and classified SQLite busy under a competing writer. A lookalike ledger with additional constraints must be refused before WAL admission. Reopened files are inspected under separately acquired authority.

The ignored `bootstrap_child` is IPC plumbing explicitly executed by the ordinary parents. The writer fixture deliberately bypasses authority to inject SQLite contention; a separate contender must return a classified busy source within the parent process deadline, confirm closure and reacquire authority before reporting. No sleep-based timing or millisecond performance SLO is asserted.

Adjacent migration unit tests use the same preparation path with test-owned histories: invalid manifests, changed embedded checksums, missing applied prefixes and failed next-migration rollback/reopen followed by corrected recovery. Actual v1/v2 upgrades preserve earlier checksums; older manifests refuse unknown later versions. These do not add a public arbitrary-SQL interface, backup/restore or power-loss proof.

## Trusted-local authority

```sh
cargo test -p taviolo-runtime --test local_authority --locked --offline
```

Eighteen ordinary cases cover durable keyed provisioning/retry, multiple principals/libraries, exact action/scope/operator checks, idempotent revoke without regrant, current-only reads/revokes, v1 upgrade, foreign/dirty/future history refusal, source-free diagnostics, actual statement/commit failures and full rollback, ID exhaustion/non-reuse, strict schema/FK/key constraints and independent-process restart/revocation.

`local_authority_child` is explicitly invoked by ordinary parents, not silently skipped behavior. Each child has a 20-second parent deadline with kill/reap cleanup, and its result must show exactly one passing fixture. A malformed real database proves failed-open retained ownership until that process exits. The private owner unit case pauses a real committed operation before close and verifies contention even if its receiver is abandoned.

These tests use the actual public/shared production paths. They do not authenticate client-supplied principals, authorize an effect after the check, certify restored/cloned ID history or establish a supported-platform/durability claim.

## Immutable local profiles

```sh
cargo test -p taviolo-runtime --test local_profiles --locked --offline
```

Thirteen ordinary cases cover exact immutable retry after later edits/reopen, conflicting contents/stale heads/gaps, library/key/case/revision separation, current ceiling and explicit replacement, fail-before-I/O bounds, safe diagnostics and exclusive/current-state requirements. Actual SQLx fixtures exercise statement rollback, failed deferred-FK commit with acknowledged closure before retry, schema immutability/replacement/sequential/key/FK constraints and refusal of v2 until explicit migration3 preparation, preserving earlier checksums and authority records.

These tests do not authenticate a remote caller, implement profile inheritance/presets or certify an explanation as a future effect permit. The adjacent owner unit fixture also commits a real profile while the result receiver is abandoned, proving ownership remains until acknowledged connection closure and that same-target recovery works afterward.

## Installation-owned store

```sh
cargo test -p taviolo-runtime --test live_store --locked --offline
cargo test -p taviolo-runtime --lib persistence::store --locked --offline
```

Eight public consumer cases cover idle ownership/exclusion, shared exact grants/revoke/replay, immutable profiles/current ceilings, current-only missing/pending-state refusal without migration, shutdown/reopen/stale clients, unpolled mutations, redacted recoverable domain failures and independent roots.

Eight owner unit cases use actual SQLite connections and the production worker/controller. Native-connection checkpoints deterministically fill the queue, abandon a queued mutation, cancel shutdown and check that root remains owned until cleanup. Startup receiver abandonment and poisoned admission fail closed. A real deferred-FK commit failure returns an uncertain result; queued work succeeds only after acknowledged connection replacement removes the connection-local failing trigger. The fixture also verifies rollback/retry after cleanup. Parent-bounded child fixtures inject panic or missing native close acknowledgement: queued work must be rejected, ownership must remain while the child lives, and kill/reap must permit reacquisition. Injection is test-only; no public callback, SQL or fault command exists. These fixtures are not proof of a real filesystem/native-close failure on every platform.

`store_audits.rs` observes only fixed SQLx audit-query counters across real startup, credentials, sessions, authority and profile requests. It requires one full native/quick/FK audit at startup with no repeated full scans, then verifies acknowledged shutdown/root reacquisition. The observer retains no SQL, parameters or credentials. This is a regression test for scan placement, not a throughput or database-size benchmark.

## Local password credentials

```sh
cargo test -p taviolo-runtime --test local_credentials --locked --offline
cargo test -p taviolo-runtime --lib credentials::tests --locked --offline
```

Public fixtures cover actual maintained-facade verification, restart persistence, exact bindings, reset/revoke/re-enable, stale observations, grant separation, bounded/redacted input, missing or unavailable state, malformed stored encodings, immutable bindings/revisions and a synthetic scheme-1 compatibility fixture. Real SQLite triggers exercise ignored updates, statement rollback and deferred-FK commit failure; copied success requires exactly one changed row. Migration tests preserve v3 records/checksums and reject old manifests after explicit upgrade.

Worker fixtures keep actual verification paused while the store serves permission requests, then reset/revoke/re-enable or shut down the store before final confirmation. Stale or unavailable identity is denied. Other cases exercise shared limits across clones, cancellation retaining active work and panic cleanup. Password-work checkpoints are private test fixtures, not a public callback or alternate authenticator. Compile-fail examples reject cloning and serializing `Password`.

## Process fixtures

`state_lock_holder_child` is an ignored IPC entry point, explicitly invoked by the parent tests. Parents wait for flushed acquisition acknowledgement, then request release or kill and reap the child. Deadlines and cleanup guards bound failure paths; assertions do not depend on sleep timing.

The owner-lifecycle, bootstrap and local-authority tests likewise invoke their ignored child entries explicitly. Do not run every ignored case indiscriminately: children require parent-owned fixtures and IPC setup.

## Mandatory Windows file-link gate

The default suite separately ignores `windows_file_symlink_is_rejected` because creating its file link requires Windows privileges. CI must run it explicitly on Windows:

```sh
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected --list
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected
```

Discovery must find exactly one case and execution must report one passing test. A zero-match filter is not verification. Setup failure, including OS error 1314, fails the gate; no capability-based successful skip is used. Default-suite success alone does not verify this fixture.

CI runs focused runtime checks on Linux and Windows. These are development checks, not a supported-filesystem or platform-support matrix.

Future device/API authentication, external credential providers, fake-adapter and external-boundary fixtures belong here. Cross-module lifecycle/recovery scenarios belong under the repository's `tests/scenarios/` boundary.

The local_sessions integration suite consumes actual login/issue/restore/logout/current-grant APIs, persistence across shutdown/reopen, credential generation invalidation, cross-service observation rejection, retained-session limits and real statement/deferred-commit errors. Private library-flow cases use independent restored requests to verify logout/save races, collision handling and fixed-record/expiry enforcement. Actual SQLite cases verify exact expiry, clock rollback after observed invalidation, maintenance limited to 64 rows, the 4096-row global limit and ignored writes/deletes. Migration from version 4 to 5 preserves credentials and all earlier checksums; these tests do not certify network cookie/CSRF/TLS or device/API behavior.

The browser_auth suite drives the actual HTTP router without a listener: discovery, password/cookie lifecycle, origin/Host/proxy/JSON bounds, expired state and classified native failures. Private HTTP fixtures verify shared rate budgets with a maintained fake clock, body deadlines with Tokio paused time, cancellation and raw-error privacy. These are application mapping tests, not a real-browser/TLS or network-parser certification.

The tls_server suite exercises actual TCP/TLS hosting with generated certificates and normal client trust/name verification: native login/logout/revocation, plaintext denial, parser/router bounds, connection saturation/recovery, graceful drain, cancellation and separate StoreOwner shutdown. Identity fixtures cover file/byte/chain/key bounds and redacted errors; Unix also rejects a FIFO without a writer. Private duplex/paused-time cases exercise handshake/header/HTTP/drain deadlines and owned-future release. These do not install global trust or qualify actual browser policy, deployment profiles, CLI shutdown or production certificate renewal.

The `http_acquisition` suite uses [controlled local fixtures](support/README.md) with the actual outbound source and native storage: original-intent binding, source-offline reopening, TLS trust/name/expiry, IPv6, redirect policy, framing/byte/header bounds, bounded concurrency, backpressure, cancel/drop/stop and current-grant revocation with retained partial bytes. Run `cargo test -p taviolo-runtime --test http_acquisition --locked --offline`. Source unit tests add mixed local DNS answers, canonical peer checks and monotonic deadlines. These tests establish no capacity or public-site compatibility claims; see the [source contract](../src/sources/http/README.md).

The `partial_reconciliation` suite checks explicit native retry/failure with retained byte accounting, same-attempt exclusion, unrelated live work, cancellation/revocation/budget limits, immutable historical replay, prior-run cursor recovery without source keys and real transaction rollback. `http_acquisition` adds actual interrupted-source retry into a verified asset; `content_recovery` kills and reaps owned children before/after retirement. Private unit tests cover abandoned replies, invalid proof contexts and v8-to-v9 metadata preservation. The API performs no physical partial-file deletion or quota certification.

Source policy tests add actual two-day HTTP cooldown persistence, redirect/authority isolation, connection gating and an owned process killed after committed feedback. Private HTTP-child tests exercise the restricted observation capability, ignored/aborted SQL, abandoned replies, current/expired/stale attempts, key loss, checked clear, bounded cooled-prefix progress and production query plans. Temporal unit tests cover backward clocks, exact expiry and manual pauses. Existing 50,000 malformed-row pressure tests remain distinct from these valid-source cases; neither establishes subscription capacity.

## Useful-work measurements

`useful_work.rs` includes ordinary observation-accounting tests and a small real transfer/offline-verification smoke case. The finite measurement matrix is opt-in:

```sh
cargo test -p taviolo-runtime --test useful_work --release --locked --offline -- --ignored --exact measure_native_useful_work --nocapture --test-threads=1
```

Run from a clean checkout after the normal correctness checks. Preserve the entire output, including failed cases. The JSON records source revision/tree/dirty state, tool versions, build profile, OS/architecture/logical CPUs, configurations and two repetitions of each case. Record additional hardware, filesystem, compiler and host-load details alongside a comparison. Dirty or debug runs are development evidence. These small loopback cases establish no production capacity, performance target or platform support guarantee.

Each case admits 16 distinct 16 KiB payloads into a fresh synthetic store, uses the existing durable selector and joined native HTTP execution, then stops the source and retains the existing scoped catalogue/read/native-hash checks. It acknowledges store closure, re-acquires the same exclusive native root authority and holds it while reading the actual bounded stored files and comparing every payload and digest. Useful work counts only results that pass both the native and post-closure offline proofs. Attempts, failed results, network requests, native context starts and deferral counters remain separate. Missing/duplicate results, unjoined work, uncertain outcomes, undelivered observations, failed verification, unacknowledged store closure or unavailable verification authority invalidate the case; invalid cases have no throughput estimate. No real source, installation data, retry policy or adaptive production setting is involved.

Native contexts and network capacity vary independently over `(1,1)`, `(1,2)`, `(1,4)`, `(2,2)`, `(2,4)` and `(4,4)`, with four durable slots and native writers, four pinned loopback origins and an eight-event observation channel. The adapter rejects requests beyond its network capacity rather than queueing them, so oversubscribed combinations are refused by this successful-work harness. Immediate and asynchronously delayed (40 ms) replies expose different controlled costs. Other source failures, bursts, cancellation and recovery remain correctness tests, not measurements in this matrix.

Latency P50/P95/P99 uses nearest rank over successful admission-to-`Finished` observations, including pre-run queue time and observation backpressure. It is **not eligible wait or service time**; both remain unavailable because the current events lack those boundaries. Execution-window and full-case rates are labeled separately; the former excludes subsequent offline verification. Native verification and post-closure offline verification have separate observed wall times (`native_verification_ms` and `offline_verification_ms`); neither is worker stage service. `store_closed_before_offline_verification` and `verification_exclusive_authority` record the actual acknowledged boundaries. Preserve earlier rows as source-stopped verification with store closure afterward; their existing `store_closed` field alone did not prove closure order. Linux process resource snapshots include CPU ticks, RSS and process-lifetime high water plus sampling time; high water is not a per-case peak. Other platforms report unavailable samples. Database contention, WAL/retained-byte gauges and isolated observer overhead are unavailable. Deferral counters are repeated scan observations, not counts of unique blocked jobs. Preserve noise and these limitations when comparing runs.

`fixtures/native-v10.json` is a synthetic snapshot captured using the unmodified v10 implementation at commit `a3fe4faddd401b3c5a7f2cf8916c96d4c39136a2`. It deliberately includes test-only key material and hex-encoded database/native files, never installation credentials. The bounded fixture loader allows only the expected relative filenames. Migration tests compare all original records, ledger entries and key/identity bytes before exercising an offline asset, pending cleanup and an encrypted pending request after upgrade. Do not replace this historical image with output from the latest implementation.

The `discovery_cycles` suite exercises actual scoped cycle/item/job transactions: six items/four admissions across owner restart, exact replay after closure/exhaustion, changed inputs, queue pressure and reused job keys, current grants, cancellation without refund, abandoned waiters, ignored writes and rollback of prior native trigger effects. Native default-pragmas cases verify immutable coupled counts/scope/receipts; the13-to14 migration fixture compares all prior tables, ledger/sequence and original files before exercising legacy/sparse profiles and the new SDK. These are not automatic discovery, calendar scheduling, device or general backup/restore acceptance.

## Durable interval occurrences

`cargo test -p taviolo-runtime --test interval_occurrences --locked --offline` exercises exact scoped revisions, anchored/catch-up positions, original receipt recovery, six/four cycle charges, ignored/failed/deferred writes and current grant checks. Its active parent kills/reaps a real child with acknowledged metadata while the native root is still owned, then recovers the same occurrence/cycle before advancing. The ignored child is only its IPC entry point; the parent runs in the normal suite. Checkpoint naming is published after complete fixture bytes, and both readiness/reap have deadlines of 20 seconds. No endpoint or production state is used.

The runtime migration suite additionally prepares a genuine published format 14 store with prior native files, profiles and cycle items. It checks all prior rows/ledger/sequences/files, atomic failed-DDL rollback, repeated preparation, old-manifest refusal and both old/new consumers after format 15. This is process and metadata recovery evidence, not power-loss, NAS, backup/restore or complete supported-platform certification.

## Discovery source identities

`cargo test -p taviolo-runtime --test discovery_source_identities --locked --offline` exercises scoped stable registration/retry, alias reassignment/unbinding and immutable historical observations, exact namespaces and Unicode bytes, current permissions, concurrent expected-head edits, bounds and redacted diagnostics. Native constraints retain stable sources and exact scoped alias history. Owned disposable databases inject ignored statements, statement failure and deferred commit failure; assertions require complete rollback, confirmed rows/heads and unchanged retry identity. A polled abandoned reply recovers after acknowledged closure. The ordinary process parent observes a fully published metadata checkpoint, proves root ownership, kills/reaps its own child within 20-second bounds and recovers both stable IDs and alias history. The ignored child is its IPC entry point, not omitted behavior. Metadata cases require no acquisition key or network.

The migration unit `v15_source_upgrade_preserves_native_profile_cycle_interval_rows_files_and_sequences` constructs genuine published format15, including committed profiles, a closed cycle/item and interval receipt/position. It preserves every prior table row, ledger entry, sequence and native file through failed-DDL rollback, successful16 preparation and idempotence; an older manifest refuses16. Existing profile/interval and new source consumers must still work. SQL1–15 and the original native fixture remain frozen. Process tests do not certify power-loss durability, restore/cloning or future provider integration.

## Discovery cycle source bindings

`cargo test -p taviolo-runtime --test discovery_cycle_sources --locked --offline` exercises exact stable-source/alias provenance, historical reassignment/unbinding, shared-library scope and current permissions. First binding refuses admitted or closed cycles; exact retry afterward preserves original selection and charges. Concurrent source choices have one immutable winner, and binding an empty interval cycle preserves its original receipt/position. Owned fixtures cover missing/wrong observations, bounded revision IDs, native retention/replacement constraints, ignored statements, statement rollback, unknown commit and an abandoned polled reply after acknowledged shutdown. A normal bounded parent observes a completely published checkpoint, proves root ownership, kills/reaps its own child and recovers the original source despite alias reassignment and cycle closure. The ignored child is IPC plumbing; metadata paths require no key or network.

The migration unit `v16_cycle_source_upgrade_preserves_all_prior_native_rows_files_sequences_and_alias_history` constructs published16 with profiles, cycle/item and interval history, two stable sources, alias reassignment and explicit unbinding. Every prior table row, ledger, sequence and native file survives failed-DDL rollback, successful17 preparation and idempotence; a16 manifest refuses17. Old source/profile/interval consumers and new binding must work together. SQL1–16 and the original native fixture remain frozen. These cases establish no power-loss, restore, provider or automatic discovery support.

## Discovery page observations

`cargo test -p taviolo-runtime --test discovery_pages --locked --offline` exercises six seen observations versus four actual admissions, immutable ordered eligibility history, within-page duplicate rejection/across-page re-observation, exact retry/body conflicts and local head/end semantics. Shared-library grants and pinned alias provenance remain current; page keys and item keys stay redacted. Cases cover the exact 256-entry boundary, empty/more/exhausted/unbound/closed states, ignored head/entry/body/advance writes, statement/deferred-commit rollback, abandoned polled replies, concurrent predecessors, native immutable/replace/complete-body/deferred-entry constraints and refusal of an incomplete current tip even during historical reads. Cancellation never refunds or erases the original charge.

The ordinary process parent verifies a complete published checkpoint and held root, kills/reaps its own child within 20-second ready/reap bounds, then recovers old pages and current charges after later progress/closure. The ignored child is its explicit IPC entry point. Synthetic HTTP intents are queued through the existing API; metadata tests perform no provider fetch and initialize no acquisition key.

Migration unit `v17_page_upgrade_preserves_all_prior_native_rows_files_sequences_and_pinned_source_history` constructs actual published17 with prior native content, profiles, source/alias history, interval/cycle/item history and an existing immutable source binding. Every old row, ledger, sequence and native file survives failed-DDL rollback, successful18 preparation and idempotence; a17 manifest refuses18. Old consumers and new page recording work together, and a same-named item in a different old cycle cannot manufacture a charge. SQL1–17 and the original native fixture remain frozen. These tests establish no raw provider cursor, automatic discovery, backup/restore or power-loss support.

The runtime unit migration module additionally checks the schema18-to19 discovery-profile storage prerequisite: every prior native row/file/ledger/sequence survives, failed upgrade rolls back rebuilt tables/triggers, repeated preparation and old-manifest refusal work, and composite native constraints reject partial variants or invalid same-library parents. A bounded owned child fixture checks real process kills before/after the coupled schema/ledger commit. Existing profile APIs explicitly refuse schema3 while exact old receipts remain available through both blocking and store-client paths. The `discovery_profiles` suite now checks typed composite consumers through blocking and StoreClient paths, mixed exact history, independent field origins/current bounds, scope/depth/invalid-handle refusal, failed/ignored/deferred writes and real process-kill recovery after later heads. Private profile units additionally test strict row decoding and resolution inside an already-held transaction followed by caller rollback. The owned child is invoked by its normal parent test. Recurring-interest adoption and effects remain subsequent integration work.

## Canonical catalogue identity

```sh
cargo test -p taviolo-runtime --test catalogue_items --locked --offline
cargo test -p taviolo-runtime --test native_catalogue_inspection --locked --offline
cargo test -p taviolo-api --test catalogue --locked --offline
cargo test -p taviolo-runtime --lib catalogue --locked --offline
cargo test -p taviolo-runtime --lib persistence::migrations::catalogue_upgrade --locked --offline
```

Eight ordinary integration cases cover shared channel/playlist canonical identity with separate provenance, lookup without invented observation, exact case/Unicode/account/scope separation, bounded typed identifiers, current grants, independent logical-item/provider-row IDs, native binding/immutability/retention constraints, failed/ignored statement rollback, uncertain deferred commit and original receipt recovery after an owned process kill and later registrations. The ignored child is invoked by its ordinary parent with a 20-second deadline, bounded stdout/stderr and kill/reap cleanup.

The five `native_catalogue_inspection.rs` cases exercise the blocking native
readers against disposable owned state. Original records and optional
source-specific provenance survive cold owner reopen without invented
observation. Foreign/missing records remain distinct from completed grant
revocation, and successful/error returns permit immediate exclusive reopen.
Nested runtime contexts are refused before a configured missing root is created.
The typed results retain their trusted Rust representation. Two cases also
exercise the three metadata-only JSON readers through the same acknowledged
scope/grant boundary, exact required envelopes and explicit null provenance.
Five independent API cases check decimal precision, required fields, additive
responses and a separate six-component schema while comparing the existing
default component document byte-for-byte.

Adjacent unit cases compose registration inside an already-held transaction and roll back all three entities, abandon an admitted request before execution and recover its original commit, and upgrade a genuine19 native/profile/source/page/charge fixture through failure, successful preparation, idempotence and old-manifest refusal. Catalogue operations do not create jobs or an acquisition key. These tests do not certify power-loss durability, remote authentication, provider discovery completeness or recurring-interest adoption.

## Durable recurring interests

```sh
cargo test -p taviolo-runtime --test recurring_interests --locked --offline
cargo test -p taviolo-runtime --lib interest --locked --offline
cargo test -p taviolo-runtime --lib persistence::migrations::interest_upgrade --locked --offline
```

Eight ordinary integration cases cover independent interests on one source, exact complete desired-body conflicts and historical replay, immutable source selection, scope/key/profile separation, stored subscription overrides and current default/group/operation precedence, fresh independent bounds, administrative intent, native constraints, failed/ignored writes and sequence rollback, uncertain commits, and original receipts after an owned process kill and later profile/interest heads. The ignored child is executed by its normal parent with a 20-second deadline, bounded output and kill/reap cleanup.

Five adjacent unit cases cover strict native decoding, explicit disabled versus omitted discovery intent, caller-held transaction and exact profile explanation without implicit commit, an admitted dropped reply, and genuine20 upgrade preservation of native/profile/source/page/charge/catalogue state and original files/sequences. Historical format19/20 assertions remain explicit before current preparation for public consumers. Retained profile, catalogue, ownership, CLI and migration suites still run through their ordinary entry points. No second profile resolver, timer, acquisition or pending-item implementation is certified by these metadata tests.

## Recorded recurring cycle policy

```sh
cargo test -p taviolo-runtime --test recurring_cycle_policy --locked --offline
cargo test -p taviolo-runtime --lib recurring_policy --locked --offline
cargo test -p taviolo-runtime --lib cycle_policy --locked --offline
```

Nine ordinary integration cases cover exact snapshot/context/origin replay after later heads/disable/closure, current scopes and budgets, one-time initial backfill across resume, no retroactive attribution to observed work, explicit legacy-interface refusal before key access, historical alias provenance, failed/ignored source/snapshot writes, deferred commit uncertainty, actual native constraints/partial-journal guards and original records after an owned process kill. The ignored child runs through its normal parent with a 20-second deadline, bounded stdout/stderr and kill/reap cleanup.

Five adjacent unit/migration cases cover frozen canonical storage bytes, strict malformed/incompatible body refusal, maximum lineage, caller-held rollback of source and snapshot, an admitted dropped reply and genuine21 upgrade preservation of all native/profile/source/page/charge/catalogue/interest rows, original files/ledgers/sequences and old receipts. Earlier historical prefix assertions remain explicit before current preparation for public consumers. These metadata cases certify neither a due-time/trigger policy nor actual pending/admission/recurring effects.

## Compound recurring pending and admission

`recurring_pending.rs` exercises the real six-observed/four-charged/two-later-without-rediscovery path, restart, raw alias/canonical cardinality and independent per-identity eligibility, multiple interests, finite keyset bounds, full256-item/exactUTF-8 boundaries and current grants. It checks independent fixed backfill selection/admission windows, both candidate orders, fresh limits, global capacity, complete request conflicts, later desired heads, administrative disable, cancellation, closure and metadata after source-key loss.

Owned failed/ignored statement fixtures cover every page/projection and window/job/input/charge/count boundary, asserting complete rollback of catalogue/projections/progress/sequences and prior observer effects. Deferred commit fixtures require an unknown outcome and acknowledged closure before reopening/retry. Native tests independently enforce complete companion page/item bindings, immutable/replacement/retained history and projection identity. A bounded owned child is actually killed after durable page/charge acknowledgement, then original observations, pending and charges are recovered after later heads, cancellation, disable and closure. The child remains ignored in isolation and is invoked by its normal parent test.

Adjacent units prove caller-held page/projection and admission/window/job/charge rollback, plus accepted page/admission requests whose replies are dropped while the owner gate is held. `migration_pending_tests.rs` uses real format22 SQL/state and frozen old policy bytes, checks failed upgrade guard restoration, unchanged native files/all earlier rows/ledgers/sequences, repeated preparation, old-manifest refusal and actual new compound use. Existing historical prefix assertions remain explicit. These are native synthetic fixtures, not provider completeness, trigger qualification, power-loss or final supported-platform acceptance.

## Bounded RSS2/Atom1 source adapter

`feed_discovery.rs` exercises supplied owned literal documents through the public compiled adapter. It verifies exact case/UTF-8/normalization-form IDs, missing/unsupported IDs without inferred fallback, namespace and parent-role separation, raw and known/unknown/missing publication dates, inherited base addresses, all enclosure choices and private continuation/consuming HTTP input conversion. Boundary cases cover inclusive body/entry/depth/text/attribute/representation/address/identity limits, complete-document refusal, ambiguous IDs/fields/navigation, declaration fields and fixed redacted diagnostics. Empty documents are observations rather than proof of source exhaustion. No network, production source, acquired code, alternate scheduler or database owner is involved.

## Final HTTP response locations

Four cases in `http_acquisition.rs` exercise one-time private final-location transfer through the existing real HTTP reader: direct response metadata/body preservation; multihop redirected feed parsing and an actual correctly resolved enclosure read; explicit final-origin transfer across two owned allowed origins; and unread finish/cancel/drop with worker/socket shutdown. Owned bytes remain verifiable after source/server closure. Copy response metadata and Debug remain URI-free; location data does not imply body completion. These are reader integration fixtures, not durable source checkpoint or recurring orchestration acceptance. Run the ordinary HTTP acquisition suite and retained feed/execution/ownership fixtures.

The [recurring source material fixtures](recurring_source_material/README.md) cover compound private evidence and original resolved admission through StoreClient, including the owned final-base/feed/media path, six/four/two restart without rediscovery and bytes verified with source/store closed. Separate cases retain full tuple and native bounds, immutable representation choice, original charges, failed/ignored writes, uncertainty, owned process kill and key-independent scoped metadata. Adjacent unit cases exercise abandoned accepted replies, caller-held rollback and genuine23 upgrade preservation. These are finite functional/process tests, not automatic recurrence, full provider/format support, hardware durability or a final-release certificate.

## Declared feed configuration

The [feed configuration fixtures](feed_source_configuration/README.md) exercise original private addresses and all five existing adapter bounds across exact replay, later heads and reopen; independent source/alias identities; current permission and key-independent metadata; finite prequeue validation; failed/ignored projection rollback; uncertain commit/connection replacement; and an actual owned process killed after committed revisions. Adjacent unit cases prove caller-held rollback, accepted abandoned replies and genuine24 upgrade preservation including real protected source pages, original charges, prior rows/files/ledger/sequences. Run the ordinary runtime entry point on supported platforms. These finite tests do not establish automatic recurrence, provider completeness, capacity, backup/restore or final-release acceptance.

`opds12_source_configuration.rs` qualifies the distinct native XML configuration family through ordinary StoreClient operations, all eight validated ceilings, feed/OPDS2 head independence, original retries, keyless metadata, held rollback, failed or ignored writes, uncertainty and killed-owner recovery. Genuine format34 history is retained by the forward35 unit regression. Configuration creates no requests, observations, charges or jobs; native XML custody and effects remain separate dependencies.

`source_configuration_protocol.rs` exercises all six native JSON exact/head readers
on disposable owned state. Five cases retain all three distinct parser families,
every selected ceiling, original references and later heads, optional
missing/foreign metadata, completed grant decisions and acknowledged close on
both success and error. Nested runtime context is refused before a configured
missing root is created. Five independent API cases check complete required
observations, decimal precision, additive/unknown-family compatibility and a
separate six-component document with byte-identical old default components.
No provider or production endpoint is contacted. Run both with
`cargo test -p taviolo-runtime --test source_configuration_protocol --locked --offline`
and `cargo test -p taviolo-api --test source_configurations --locked --offline`.

`opds12_document_custody.rs` retains distinct supplied whole XML against exact typed configuration revisions. It covers all parser ceilings, document kinds and inherited context, byte/part boundaries, cold full-input retries, keyless metadata, scopes and complete native recovery without source or capture effects. Its owned child retains the existing20-second readiness deadline; native migration36 uses the separately produced accepted-format35 historical fixture.

`recurring_opds12_runs.rs` covers distinct typed XML anchored ownership through the existing job policy and acquisition owner. Its contracts preserve original configuration/policy/ticks, exact retries, current grants and all eight fresh XML ceilings, shared feed/JSON/XML capacity, cross-family schedule exclusivity, native rollback/unknown commits and owned killed/reaped recovery. Format37 installs no source consumer or capture path; the mandatory platform fixtures and20-second child readiness stay unchanged.

## Single-job HTTP and SDK observation

`http_job_observation.rs` uses owned synthetic state and normal session lifecycle
operations to check the read-only single-job route and SDK. It covers exact queue
projection parity, source-key-independent cold restore, acknowledged SDK closure,
missing/foreign records, current grants, logout, explicit configuration, unavailable
owners and the absence of mutation/query semantics. No provider or production
endpoint is contacted. These in-process tests do not qualify browser cookie/TLS
enforcement, a deployed host or a stable complete public API.

## Implemented browser service contract

`browser_contract.rs` drives the real in-process router using the API crate's
explicit service description: discovery, normal login, restored session status,
empty/nonempty queue observations, exact single-job projection, missing records,
logout and inactive-cookie handling. It checks
documented status/media/DTO and response headers, plus default omission of both job resources.
Owned metadata admission starts no source request. The test retains the native
owner through acknowledged shutdown. It qualifies this draft composition, not
real browser/TLS hosting or a complete supported-client API matrix.

## State-free SDK contract export

`browser_schema_export.rs` calls the public native JSON export with no state or
configuration input. Both explicit compositions must match the API crate's
reviewed service snapshots byte-for-byte, including the trailing newline; repeat
calls remain deterministic. The standalone CLI suite consumes this same facade.
No listener or source is started and no owner/permission/transport qualification
is inferred from exporting the description.

## Owned SDK browser hosting

`browser_host.rs` exercises the blocking native host through generated fixture
certificates and disposable prepared roots. Six cases retain exclusive native
ownership until stop, positively reopen the root after ordinary stop/readiness
failure/occupied bind/invalid budgets, and refuse nested runtime entry before
root access. Actual verified loopback TLS drives discovery, login, restored
status and queue observation across two host instances for session-only,
queue-enabled and explicit operator-denied compositions. A held shutdown channel
keeps those hosts active until the independent fixture finishes; request and
readiness deadlines bound fixture waits. No production endpoint, external trust
change, source acquisition, real browser or complete server release is involved.

## Explicit HTTP job cancellation

`http_job_cancellation.rs` exercises the separate control composition using
ordinary sessions and disposable owned jobs: idempotent ready cancellation and
cold reopen without a source key, running cancellation with retained capacity,
current scope/operator/grant/logout requirements and unchanged read-only routes.
The harness consumes the generated control operation and existing response DTO.
No source transfer, provider, client UI or production host is involved.

```sh
cargo test -p taviolo-runtime --test http_job_cancellation --locked --offline
```

## Session-scoped native HTTP admission

`authenticated_http_admission.rs` consumes the public `SessionService` SDK over
disposable prepared state. Three ordinary cases cover exact replay at capacity
and cold restored sessions; completed logout, password revision, grant revocation,
absolute expiry, operator denial and separate service context; and unavailable
admission after acknowledged owner closure. Denied operations leave the queue
empty. Sources are fixed owned `.invalid` fixtures and no network is contacted.
These tests establish native admission composition, with no additional HTTP route,
source worker, browser, production provider or complete stable API qualification.

```sh
cargo test -p taviolo-runtime --test authenticated_http_admission --locked --offline
```

`discovery_profile_protocol.rs` exercises versioned profile metadata through
disposable owned profile state: exact desired/current provenance, equal-number
revision positions, legacy histories after later heads, current bounds and
original errors, acknowledged closure, all backfill/parallelism source cases and
the established profile worker bridge. No external source or production state is
used.

## Calendar planning

`calendar_planning.rs` exercises the real bundled calendar adapter against literal UTC expectations: New York/London gaps and folds, Lord Howe's half-hour changes, Apia's skipped civil date, fold pagination and exact replay boundaries, anchored weekly/monthly/leap behavior, bounded latest catch-up, rollback and unsupported ranges. One owned test child verifies that a different `TZ` and an absent system database do not change the selected bundled rules; it must exit positively within its test deadline. These fixtures start no source service and establish no durable calendar adoption or automatic scheduler acceptance.

`calendar_checkpoints.rs` reloads the real bundled rules between checkpoint export and restoration. Literal UTC expectations verify New York's second fold occurrence and a partial-fold window ending before that occurrence becomes due. A yearly April31-with-skip rule retains bounded empty-page progress across reload rather than restarting its permanently skipped prefix. These tests use no database, timer, network or production input; durable adoption is exercised separately below.

`calendar_rule_snapshots.rs` exercises full retained-rule export/restoration, canonical names, exact fold checkpoints/cutoffs and bounded stored metadata. Synthetic retained name/release labels absent from the current provider use the pinned `jiff-tzdb1.0.1` public UTC/fixed-offset bytes, with binding literals independently computed using Python's standard SHA-256. Literal UTC expectations distinguish two retained rulesets under the same owned name. These fixtures prove restoration without current-provider lookup; they do not claim historical IANA-release or database-upgrade qualification.

## Durable calendar adoption

`calendar_decisions.rs` uses owned disposable state for complete daily/weekly/monthly policy and retained-rule round trips, historical edits and exact lost replies after later heads. Literal New York fold and Apia tied-instant expectations verify separate civil identities and cycles. Bounded empty month searches, completed empty windows, Latest coalescing and clock rollback preserve original checkpoints and last occurrences across acknowledged close/reopen. Current grants, independent library identity, operator denial, explicit gap/fold rejection, failed/ignored cycle and decision writes and deferred commit failure leave the documented durable outcomes.

`native_calendar_decisions.rs` exercises the blocking composition and confirms owner release after every call. The in-process transaction test rolls back an otherwise successful decision/cycle with the caller's transaction, then commits and replays the same input. Genuine format43 migration fixtures compare all122 legacy tables, ledger prefix, existing schema and original files before and after actual44 preparation and reprepare; a failed44 DDL transaction retains the original43 state before normal preparation succeeds. The preserved48-byte offline asset remains readable. These fixtures do not establish hardware power-loss durability, automatic source scheduling or a stable calendar network API.

## Calendar source ownership

`calendar_source_ownership.rs` exercises the public privileged SDK with disposable owned state. Its nine cases cover all three source families, original source/schedule/family/time and cold replay without a source key, changed ownership, later heads/disable, kind2 intent, current grants/scope, previous empty calendar decisions, standalone decision refusal and interval exclusivity in both orders. Failed/ignored statements roll back observer effects; a deferred commit reports uncertainty and an identical cold retry cannot adopt partial state. Fixture setup, contracts and transaction cases are separated under `calendar_source_ownership/`.

`migration_calendar_source_tests` uses genuine accepted47 bytes rather than constructing prior state with the new code. The four cases retain all127 original table projections and complete47 ledger, mixed policy kinds, rowids, old schema objects and all foreign-key fields through actual48 preparation/reprepare, DDL rollback and separate closed copies. The exact old47 manifest refuses48 without a database-byte change, and the current SDK still reads both original policy kinds without rewriting material. No source run, timer, network contract or whole-product acceptance is inferred.
