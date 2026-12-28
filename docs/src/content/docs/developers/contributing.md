---
title: Contributing
description: Real repository and documentation development commands, verification responsibilities and contribution boundaries.
---

Start with the implementation state, not an assumed content-service build. Rust core rules, independent draft DTOs/schema, owned SQLite state, trusted-local authority, acquisition claims and supplied-byte native storage exist alongside bootstrap validation, offline commands and browser/TLS library hosting. Other runtime modules/clients remain ownership placeholders. No deployed content service is runnable.

## Repository tooling

From the repository root, use the Node version in `.node-version` and pnpm version in `package.json`:

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm check
```

This runs Markdown/JavaScript lint, tooling tests, tracked-file hygiene, repository links and workflow-policy checks. The repository checker reads the Git-index snapshot, so stage intended public changes before using it to verify a commit.

GitHub additionally runs dependency review, zizmor and CodeQL. Renovate manages version updates; Dependabot handles security alerts/fixes. Do not add duplicate version-update bots.

## Rust library development

Use rustup and the stable toolchain pinned in `rust-toolchain.toml`:

```sh
rustup toolchain install --no-self-update
cargo fetch --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --all-targets --locked --offline
cargo test --workspace --doc --locked --offline
cargo tree -p taviolo-core --locked --offline
```

These checks cover dependency-free core rules, draft DTO/schema components, owned SQLite state/migrations, credentials/sessions, browser/TLS mapping and native acquisition/storage. Offline validation requires the pinned toolchain and locked dependency graph to be fetched first. Unattended server composition, other typed profile families/presets and separately scoped device/API access remain separate work; no public raw SQL API is provided.

### Runtime ownership fixtures

The guard requires a trusted, stable, pre-existing local directory. It holds a private, non-Clone exclusive-lock handle and leaves the persistent `instance.lock` file in place on release. It is not an authentication, hostile-writer confinement or database-durability boundary.

The default runtime suite includes process tests and compile-fail rustdoc examples:

```sh
cargo test -p taviolo-runtime --locked --offline
```

Ignored IPC entry points are invoked by their parent tests. A separate ignored Windows file-symlink case requires privileges and must run explicitly on Windows:

```sh
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected --list
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected
```

CI checks that discovery finds exactly one case and fails on setup or assertion errors; execution must report one passing test. Zero matches or a passing default suite are not verification of this case. See the [runtime fixture guide](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/tests/README.md). Linux/Windows development checks do not establish an installation-support matrix.

### SQLite preparation fixtures

The complete runtime command above must include both integration targets and the owner lifecycle unit tests. They can also be inspected individually:

```sh
cargo test -p taviolo-runtime --test sqlite_contract --locked --offline
cargo test -p taviolo-runtime --test database_bootstrap --locked --offline
```

The first tests the actual bundled SQLite identity/options, FTS5, disabled SQL extension loading and SQLx migration semantics. The second calls the public preparation API, checks reopened files under new authority and exercises history/foreign-file refusal, recovery, real closure, fail-closed retention and bounded SQLite busy. Unit fixture histories also prove rollback of a failed next migration and corrected recovery through the production preparation path.

SQLx 0.9.1 selects compatible native `libsqlite3-sys` 0.40.0, bundling SQLite 3.54.1; newer 0.41.0 is outside its native range. Keep embedded migration bytes immutable and LF-only. No arbitrary runtime SQL or migration-directory API is exposed.

Preparation is synchronous and returns no live connection/pool. The worker holds authority until explicit close acknowledgement. Unconfirmed establishment/closure or unwind can require process restart; never delete `instance.lock`, database, WAL or SHM files to bypass retained ownership. These are bounded preparation guarantees, not a durable execution kernel, backup/restore or power-loss/platform certification.

### Bootstrap configuration fixtures

```sh
cargo test -p taviolo-runtime --test bootstrap_configuration --locked --offline
```

Twelve ordinary cases exercise the strict operator JSON parser: required schema version, native absolute state root and nonzero parallelism ceiling; unknown/duplicate fields, wrong types and malformed input; 65536-byte input bound, redacted diagnostics and no state effects. The existing full runtime CI command includes this suite on both platforms.

See [configuration usage and JSON example](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/configuration/README.md). Parsed values have read-only accessors; errors keep no raw input/parser source and Debug redacts the root. `from_json` has no I/O; the explicit reader/file loaders below remain separate from preparation, authentication, presets and persisted profiles.

### Bounded loading and offline commands

```sh
cargo test -p taviolo-runtime --test bootstrap_loading --locked --offline
cargo test -p taviolo --locked --offline
cargo run -p taviolo --locked --offline -- --help
cargo run -p taviolo --locked --offline -- check-config --config operator.json
cargo run -p taviolo --locked --offline -- prepare-state --config operator.json
```

Create the explicit JSON file using the linked format first. Reader/file loaders consume at most the 65536-byte document budget plus one byte, reject read errors after a valid prefix and check the opened file's regular-file metadata. The operator controls the source and keeps it stable; selected symlinks/aliases follow the file. There is no automatic discovery/environment merging, permission certification, atomic snapshot or underlying I/O deadline.

`check-config` only loads/validates, without creating/acquiring state. `prepare-state` validates first and invokes existing owned SQLite preparation on a pre-existing trusted local root; it prints copied observations and exits, not a listener or live session. Exit statuses are 0 for success/help, 2 for syntax and 1 for operational errors. Diagnostics omit supplied paths/values and raw error sources.

The complete CLI package runs in the existing Linux/Windows runtime matrix without narrowing runtime coverage or changing required contexts. Eleven portable command cases cover grammar, effects, authority, limits/privacy and native Unicode paths, plus an output-error unit. Unix adds non-UTF8/source-alias cases; Linux adds actual FIFO rejection through a child with a kill/reap deadline. See [offline command usage](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo/README.md).

### Trusted-local authority

```sh
cargo test -p taviolo-runtime --test local_authority --locked --offline
cargo test -p taviolo --test local_authority_commands --locked --offline
cargo run -p taviolo --locked --offline -- provision-local-scope --config operator.json --request-key primary-scope
```

The state root must already exist and remain trusted/local. Provisioning validates the key/configuration, prepares or upgrades the store, then atomically creates a principal record, library scope, catalogue-read grant and retry receipt. These are local authority records, not authenticated accounts or a content catalogue. Runtime calls core's exact operator-restricted grant rule, using the same private owner/acknowledged-close lifecycle.

Keys are case-sensitive 1-64 ASCII letters, digits, `.`, `_` or `-`. Same-key retry returns the original IDs without regranting a revoked permission; a different key creates another scope. Local IDs are not credentials or a global/wire namespace. Database version 22 is independent of bootstrap JSON version 1. Migration12 adds a scoped job-ID index; migration13 adds one immutable profile revision identity with legacy and sparse payloads. Migration14 adds immutable scoped discovery-cycle/item charges coupled to the existing HTTP intent transaction. Migration15 adds exact interval policy revisions and atomic occurrence/cycle/progress bindings. Migration16 adds stable scoped provider identities and separate immutable alias revisions. Migration17 pins stable source/alias provenance to an empty cycle before admission. Migration18 adds bounded immutable page observations and atomic local head progress. Migration19 prepares composite discovery-profile storage in the same immutable revision sequence, retaining foreign-key checks throughout the transactional table replacement. Earlier migrations and legacy records remain unchanged. Prepare state explicitly before using the current binary. Older manifests refuse the upgraded store; an older binary requires a consistent pre-upgrade backup, not an in-place downgrade.

Commit can precede an output or close error. After any required restart, retry provisioning with the same root/key. Do not delete receipts, reset ID allocation, rewrite migration checksums or remove state files as recovery. The library's current permission checks/revokes do not create/migrate a store; a check is an observation, not permission for an effect after ownership is released.

Eighteen ordinary runtime authority cases cover exact scope/action/revoke boundaries, retries/restart, constraints, ID exhaustion, v1 upgrade/refusal and actual statement/commit rollback. The additional CLI suite has nine portable cases plus native non-text-key rejection on each OS. Unit tests also verify ownership through a real committed operation with an abandoned waiter and same-key recovery after output rejection. Full existing CI commands include these suites; no new check contexts or privileges are added.

No server, remote authentication/session/credential subsystem, live database pool, restore/incarnation safety or supported-platform claim follows from these operations. See [authority policy and failure semantics](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/README.md#trusted-local-authority).

## Immutable local profiles

```sh
cargo test -p taviolo-runtime --test local_profiles --locked --offline
cargo test -p taviolo --test local_profile_commands --locked --offline
cargo run -p taviolo --locked --offline -- revise-local-profile --config operator.json --library 1 --profile-key normal --expected-revision 0 --parallelism 3
cargo run -p taviolo --locked --offline -- explain-local-profile --config operator.json --library 1 --profile-key normal --revision 1 --parallelism 2
```

Runtime can append immutable library-scoped parallelism revisions and explain an exact revision against a currently supplied ceiling. Identical retry returns the addressed snapshot even after later edits; stale/gapped edits and changed target contents conflict. An explicit explanation value replaces the stored preference without changing history or silently clamping. Both APIs require an existing current database; explicit preparation upgrades to database8 while preserving prior state/history, and profile values retain independent schema1.

Use the actual library handle returned by provisioning; `1` is illustrative. CLI numbers must be canonical ASCII decimal without signs, whitespace or leading zeros. Only expected revision0 is valid as zero; other IDs/revisions and parallelism must be positive within local storage bounds. Malformed syntax returns2, invalid values/operation failures1, and success0. Paths and profile keys never print; explanations read the ceiling from the current validated configuration, not stored history. A failed output write can follow commit: after any required restart, retry the same expected revision and complete desired contents rather than advancing to a new edit.

Thirteen ordinary runtime cases exercise replay, exact selections, bounds, policy, statement rollback, failed commit, immutable schema constraints and explicit v2 upgrade with preserved earlier checksums/data. The CLI suite adds ten portable cases plus native non-text-key/numeric rejection on each OS; output-rejection unit coverage includes recovery after a later edit. The shared owner fixture checks real committed-profile closure with an abandoned waiter. These are trusted-local APIs, not remote authentication; Sparse parallelism inheritance is implemented through the same core and store; presets, other typed families and execution enforcement remain future work. See [profile API and recovery semantics](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/README.md#immutable-local-profile-revisions).

### Sparse behavior revisions

`revise-behavior-profile` stores an optional parallelism scalar (`inherit` or1..65535) and an optional exact same-library parent, using the same expected-head/retry contract. `explain-behavior-profile` reads an exact legacy or sparse revision, with native desired default1, optional operation replacement and the current bootstrap ceiling. The SDK also accepts explicit current group/default inputs. Parent edits do not alter earlier pinned references. Cycles, missing exact parents and more than16 selected revisions fail with bounded typed diagnostics; no receipt is created on rejection.

Legacy exact reads and identical retries remain valid after a sparse edit. The old command cannot append a schema1 revision after a schema2 head or explain a sparse payload; use the behavior operation. All payloads share one immutable revision sequence. The commands read no stdin, print no profile names/paths, and return only after acknowledged store closure. A preference or explanation does not authorize execution, reserve resources or persist an effective job plan.

```sh
taviolo revise-behavior-profile --config operator.json --library 1 --profile-key child --expected-revision 0 --parallelism inherit --parent-profile parent --parent-revision 1
taviolo explain-behavior-profile --config operator.json --library 1 --profile-key child --revision 1
```

Use actual provisioned IDs and an existing exact parent. Profile schema2, database format19 and bootstrap JSON schema1 are independent. Prepare explicitly before using the current binary; older manifests refuse the upgraded database. No in-place downgrade, generic restore or untrusted-host enforcement is certified by these tests.

### Typed discovery preferences

The dependency-free core now provides `policy::discovery::resolve_discovery_policy`. It shares bounded exact ancestry with the existing parallelism resolver and resolves cadence, recurring logical-item limit, initial-backfill intent and durable candidate-observation order independently. Complete caller-supplied defaults, nearest exact named template, group, subscription and operation replacements apply in that order. Omission inherits, while explicit disabled backfill replaces the whole initial choice. Results explain per-field origins, the exact selected chain and fresh operator bounds.

Desired values are positive typed numbers. Current minimum interval, recurring-admission ceiling, initial-admission ceiling and recent-selection ceiling are supplied independently; zero item ceilings refuse positive requests without clamping. A valid recent-selection window can be larger than its admission budget. All selected ancestry must resolve even when later layers provide complete preferences. Existing parallelism API, stored payloads and CLI precedence remain unchanged. Both families retain 16 selected revisions, 64 relevant revisions per packet, exact parents, bounded error paths and deliberate structured explanation data.

```sh
cargo test -p taviolo-core --test discovery_policy --test profile_inheritance --test profiles --locked --offline
```

Schema19 now prepares the storage prerequisite for composite discovery-profile payloads. Native upgrade/rollback/idempotence tests preserve genuine format18 state and check old-manifest refusal; owned process kills bracket the coupled format/ledger commit. Existing scalar/sparse APIs refuse composite selections or fresh edits while retaining exact old receipts. The native blocking and StoreClient helpers `revise_discovery_profile` and `explain_discovery_profile` now consume schema3 through the same profile owner. `DiscoveryProfileContext` supplies complete explicit defaults, separate group/subscription/operation discovery patches and fresh independent bounds; copied origins and exact lineage accompany the result. An explicit parallelism facet retains the existing scalar-context semantics. New reads project legacy discovery omission without rewriting old payloads; new writes compare the entire desired body and exact target for historical retry. Run `cargo test -p taviolo-runtime --test discovery_profiles --test behavior_profiles --test local_profiles --locked --offline` and `cargo test -p taviolo-runtime --lib persistence::local_profiles --locked --offline`, plus retained CLI and migration tests. Fixtures cover strict stored decoding, scope/depth, statement rollback/deferred commit failure, caller-held transaction rollback, acknowledged shutdown and real process-kill recovery after later heads. Composite CLI, recurring-interest adoption and effects remain integration work.

The core resolver is pure; the native SDK supplies persistence and current copied explanations. Neither mechanism selects or admits pending items, establishes publication time or a source creation frontier, activates backfill/recurring effects, or replaces current grants/resource reservations. Exact policy/layer snapshots, adoption into interests, source identity/interest history, publication-aware ordering, provider continuation and full effective execution-plan enforcement remain integration work. See the [policy contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-core/src/policy/README.md).

### Logical-item cycle SDK and CLI

The trusted local StoreClient can open/replay an immutable scoped cycle limit, inspect/close that cycle and atomically admit one logical item with its ordinary HTTP intent/input and one charge. Six new items with limit4 admit four. Exact original item/input replay remains recoverable after capacity, closure or owner restart; current grants still apply. Closing, cancellation, failure and unknown execution do not refund a charge. Reused manual/other-cycle job keys cannot manufacture a new item receipt.

The native tests cover current scope, original-input conflicts, lost waiters, failed/ignored writes, actual job/input/count rollback and coupled immutable SQLite constraints. The genuine historical fixture verifies all earlier table/ledger/sequence and file preservation through13-to14, rollback, idempotence and old-manifest refusal. The SDK also has blocking native wrappers and offline cycle CLI commands. Wire resources, source discovery/cursors, backfill, automatic interval/calendar/catch-up and effective profile-plan composition remain integration work. See the [cycle contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/acquisitions/README.md#logical-item-discovery-cycles).

The CLI provides `open-discovery-cycle`, `inspect-discovery-cycle`, `close-discovery-cycle` and `admit-cycle-http` with explicit configuration, principal/library and exact cycle/item identities. Admission reads one bounded piped HTTP source and requires explicit positive byte/attempt/pending limits; metadata commands read no stdin. It queues the existing intent without starting a transfer. Success metadata follows acknowledged store shutdown, with no key/URL/path echo. Recover output loss with the identical tuple, including after closure/exhaustion. See [command grammar](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo/README.md#discovery-cycle-commands).

Real binary cases cover the six/four flow, held stdin, process restart, current grant failures and exact original replay. Units enforce canonical numeric/key bounds before configuration/source IO and check root release in a rejecting output writer. Pure core interval planning separately supports finite anchored catch-up pages and revision/clock bounds; it is not an automatic scheduling loop or a calendar/timezone adapter.

The trusted native interval SDK now persists immutable scoped policies with `revise_interval_schedule`, observes an exact revision with `inspect_interval_schedule`, and commits at most one due occurrence with `plan_next_interval_cycle`. It uses the same StoreClient, current grant checks and discovery cycle authority. The caller supplies the exact revision, previous position and observed UTC cutoff; repeat that identical tuple after an unobserved result. Stored progress and the original cycle commit together, including latest catch-up's omitted-tick count. These are not discovery-completeness counts.

The offline anchored interval commands now consume that same SDK with current grants and acknowledged exclusive native closure:

```sh
taviolo revise-interval-schedule --config operator.json --principal 1 --library 1 --expected-revision 0 --anchor 1700000000 --interval-seconds 43200 --catch-up all --item-limit 4 < interval-key.json
taviolo inspect-interval-schedule --config operator.json --principal 1 --library 1 --schedule 1 --revision 1
taviolo plan-next-interval-cycle --config operator.json --principal 1 --library 1 --schedule 1 --revision 1 --previous-tick none --observed-at 1700000000
```

Use actual handles and explicit anchor/cutoff/policy; edits read strict 8192-byte JSON exactly`{key}` using the existing exact 1..64-byte ASCII key grammar, while inspect/planning read no stdin. Scalar/document checks precede configuration/state. All/Latest are explicit, numeric tick 0 differs from literal `none`, and planning builds any previous position against the same exact revision. At most one due occurrence/empty cycle/position is committed through the SDK. No due reports `found false` without mutation, timer/source/job/key/network effect or checkpoint. New planning needs the current exact head/position; original committed tuples remain recoverable after later progress/edits/closure under current grants. A changed committed cutoff/predecessor or original policy body conflicts; never automatically substitute a newer expected value. Safe output omits keys/paths and reports original receipts with current planning/cycle charge observations. The resulting empty cycle can use the existing source-binding/page/admission operators, without a second planner or refilled budget. Run `cargo test -p taviolo --test interval_schedule_commands --locked --offline` plus interval reader/CLI units, retaining SDK and source/alias/binding/page/cycle suites.

Run `cargo test -p taviolo-runtime --test interval_occurrences --locked --offline` and the runtime migration suite. Fixtures cover owner restart/real process kill, shared-library scope, current revocation, immutable edits, closed/full-cycle replay, ignored writes, deferred commit failure, lost replies and preserved format14-to15 state. Schedule metadata does not initialize or require a source key. A new revision has its own position and requires explicit evaluation; it neither replans old jobs nor refunds their charges. Provider continuation/pending-interest history, effective profile snapshots, calendar rules, interval wire resources and unattended dispatch remain integration work. See the [interval SDK contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/acquisitions/cycles/README.md).

### Stable source identities and mutable aliases

The trusted native SDK now separates exact provider identities from mutable lookup names. Use `register_discovery_source`, `find_discovery_source` and `inspect_discovery_source` for stable local records; use `revise_discovery_source_alias`, `resolve_discovery_source_alias` and `inspect_discovery_source_alias` for exact expected-head edits and current/historical observations. Scope includes principal/library and a trusted adapter/account namespace, with fresh CreateJob/operator checks on every operation.

The offline CLI also provides `register-discovery-source`, `find-discovery-source` and `inspect-discovery-source` through the same native owner and SDK:

```sh
cargo run --locked -p taviolo -- register-discovery-source --config operator.json --principal 1 --library 1 < source-identity.json
cargo run --locked -p taviolo -- find-discovery-source --config operator.json --principal 1 --library 1 < source-identity.json
cargo run --locked -p taviolo -- inspect-discovery-source --config operator.json --principal 1 --library 1 --source 1
```

Use actual authorized local handles. Register/find read one strict piped UTF-8 JSON object, such as `{"namespace":"example-account","identifier":"provider-source-123"}`, bounded to 8192 raw bytes. Only those two fields are accepted, using the existing exact SDK bounds; terminal input is refused. Inspection reads no stdin. Lookup never creates an absent source, and unknown/foreign inspection returns a fixed unavailable error. Success output follows acknowledged native closure and includes safe handles/scope and registration replay state, without identity values or paths. Keep private identity values in an operator-controlled input stream. Repeat the exact registration tuple after lost output; every operation still requires the current download grant and already prepared schema22, without source-key access or network effects. This is a local operator format, not a stable wire API.

Run `cargo test -p taviolo --test discovery_source_commands --locked --offline` and the native source-input/CLI unit tests. They cover exact replay/restart, open stdin, unequal shared scope, current grants, strict input bounds, private errors and partial-output recovery.

The alias operator commands consume the same SDK, with private names supplied through an operator-controlled stream:

```sh
cargo run --locked -p taviolo -- revise-discovery-source-alias --config operator.json --principal 1 --library 1 --expected-revision 0 --target-source 1 --observed-at 1700000000 < source-alias.json
cargo run --locked -p taviolo -- resolve-discovery-source-alias --config operator.json --principal 1 --library 1 < source-alias.json
cargo run --locked -p taviolo -- inspect-discovery-source-alias --config operator.json --principal 1 --library 1 --alias 1 --revision 1
```

Use actual authorized handles and observation time. Revise/resolve read exactly `namespace` and `alias`, such as `{"namespace":"example-account","alias":"example-channel"}`, through the shared strict 8192-byte loader and existing exact SDK bounds. Inspection reads no stdin. Expected revision starts at zero and must remain below signed maximum; exact inspection requires a positive revision. All canonical scalar/document checks precede configuration/store access. Literal `--target-source none` explicitly records unbinding, distinct from unknown `found false` lookup and never inferred from an upstream failure. The target must already belong to the same scope/namespace.

Repeat the identical expected revision/name/target/UTC time after lost output to recover the original receipt after later heads. Changed contents at that original predecessor conflict; choosing another current predecessor is a new edit, not recovery. Output contains safe local alias/revision/target/time/current/replay observations after acknowledged native close, without private names or paths. An old receipt can be `current false`, and every read/edit/retry still checks the current grant. Reassignment/unbinding preserves old sources, history and pinned work; it neither authorizes later effects nor retargets execution. Metadata needs no acquisition key or network. Run `cargo test -p taviolo --test discovery_alias_commands --locked --offline` plus alias input/CLI and retained stable-source command tests.

Alias reassignment appends history without changing either source ID. An explicit unbinding is distinct from an unknown name and must not be inferred from temporary upstream failure. Identical expected revision/target/UTC observation retries recover the original revision after later edits; changed bodies conflict. Page/history composition pins the stable source and any exact alias provenance through the immutable cycle-source binding, rather than re-resolving a mutable name at effect time.

Namespace keys use the existing bounded ASCII grammar. Stable IDs and alias keys retain exact bounded UTF-8 bytes without case folding or Unicode normalization. Trusted adapters supply canonical noncredential metadata; the parser checks shape, not whether text is a credential. Debug output is redacted and the API has no address/authentication fields. Source metadata needs no acquisition key.

Run `cargo test -p taviolo-runtime --test discovery_source_identities --locked --offline` and the migration unit suite. Fixtures cover concurrent edits, grant changes, ignored/failed/deferred writes, lost replies, native constraints and owned process recovery. Genuine15-to16 upgrade checks retain all prior rows, files, ledgers, sequences and committed interval history. Provider adapters/continuation, backfill, source wire resources, automatic dispatch remains integration work. See the [source identity contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/acquisitions/cycles/README.md#stable-sources-and-mutable-aliases).

### Immutable cycle source provenance

The native SDK now provides `bind_discovery_cycle_source` and `inspect_discovery_cycle_source`. Supply an existing empty open cycle, its scoped stable source and optional exact alias observation. Historical alias provenance remains pinned after reassignment or unbinding; the operation never resolves a name to select a different target. First binding refuses already admitted or closed work. Identical retry recovers the original binding after either state change; a changed source or alias reference conflicts. Every call still checks current CreateJob/operator permission.

Binding does not alter cycle limits/counts, interval positions/receipts, intents or source/alias history. An empty interval-created cycle can be bound explicitly through the same transaction, while existing unbound manual cycle consumers remain valid. Metadata does not initialize an acquisition key. The page SDK uses this pinned identity and separately retains seen/eligibility observations while joining current admitted charges; source binding itself does not start discovery.

The offline `bind-discovery-cycle-source` and `inspect-discovery-cycle-source` commands now consume this same SDK and acknowledged native lifecycle:

```sh
taviolo bind-discovery-cycle-source --config operator.json --principal 1 --library 1 --cycle 1 --source 1 --alias 1 --alias-revision 1
taviolo inspect-discovery-cycle-source --config operator.json --principal 1 --library 1 --cycle 1
```

Use actual authorized handles. Omit both alias options for a selection without alias provenance, or provide the exact historical reference as a complete pair. Both commands read no stdin, even an open pipe or terminal; canonical positive signed-range handles are validated before configuration/state. Output selects safe cycle/source/alias/revision/binding-time metadata after closure. Unknown/unbound inspection reports `found false`. Repeat the exact complete selection after lost output to recover the original binding time, even after admission/closure or alias changes; never substitute a current lookup. Every read/replay requires current grants, and no source key/network is opened. The commands neither create work nor refund charges or alter interval occurrences. Run `cargo test -p taviolo --test discovery_cycle_source_commands --locked --offline` and the cycle-source CLI unit tests, retaining source/alias/cycle suites.

Run `cargo test -p taviolo-runtime --test discovery_cycle_sources --locked --offline` and the migration suite. They cover exact retry, concurrent choices, failed/ignored/deferred writes, lost replies, native constraints, owned process recovery and genuine16-to17 preservation, including preexisting source/alias and interval history. Older binaries require a consistent pre-upgrade backup rather than ledger edits or an in-place downgrade. See the [cycle source contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/acquisitions/cycles/README.md#pinning-a-cycle-source).

### Bounded page observations

The trusted native SDK provides `record_discovery_page`, `inspect_discovery_page` and `inspect_discovery_page_head`. A page uses an existing bound cycle, bounded retry key, exact previous local sequence, explicit observation time, more/exhausted status and up to 256 ordered logical-item/eligibility observations. Within-page duplicates are refused; later pages may re-observe an item without rewriting earlier eligibility. Repeat the complete original tuple after lost output. Changed bodies/predecessors conflict, while original receipts remain recoverable after later pages or cycle closure under current grants.

Page recording creates no job or charge. Reads join the existing original cycle/item/job receipt: six seen/eligible observations can show four admitted jobs and two unadmitted items. Cancellation, closure or later ineligibility never erases/refunds an earlier charge. Returned observation bodies remain immutable; cycle status, current-head flag and admission visibility are current metadata, not later effect permission or implemented profile enforcement.

Entries, complete body and local head progress commit in one existing acquisition transaction. Ignored/failed statements and uncertain commits retain the original retry identity. Both historical and current reads refuse an incomplete tip. Keys are redacted; metadata has no source URL, raw provider token or credential field and needs no acquisition key. Local sequence is not a provider resume token. Actual provider continuation, backfill/source-withdrawal policy, pending interests, wire/CLI resources and automatic dispatch remain required integration work.

The offline native page consumers now expose this same SDK with current scoped grants and acknowledged exclusive owner closure:

```sh
taviolo record-discovery-page --config operator.json --principal 1 --library 1 --cycle 1 --expected-previous 0 --observed-at 1700000000 --end more < page-observations.json
taviolo inspect-discovery-page --config operator.json --principal 1 --library 1 --cycle 1 --sequence 1
taviolo inspect-discovery-page-head --config operator.json --principal 1 --library 1 --cycle 1
```

Use actual handles/time and retain the exact original tuple. Record accepts strict piped JSON containing only `key` and `items`, with each item containing only `item` and explicit `eligibility` (`undetermined`, `eligible`, `ineligible`). Existing exact 1..64-byte ASCII SDK key grammar applies. The complete raw document is bounded to 65536 bytes and zero through 256 unique ordered items, with an extra-byte sentinel; source/alias documents retain 8192 bytes. All scalar/document checks precede configuration/state, terminal record input is refused, and both reads consume no stdin. These local prerelease observations contain no provider continuation/token/source-address fields and create no work or source key/network effect.

Safe bounded output omits page/item keys and separates seen/historical eligibility counts from current original job/charge joins and cycle progress. Cancellation never refunds admission. Exact original replay after later heads/closure preserves the page while current-head/cycle/admission observations may change; unknown `found false` remains distinct from a valid empty page. `exhausted` stops new pages in that cycle but does not establish permanent withdrawal or completion. Never resolve a mutable alias again or automatically replace a stale original predecessor. Run `cargo test -p taviolo --test discovery_page_commands --locked --offline` and page reader/CLI units, retaining source/alias/binding/cycle suites. Real binary cases cover six seen/four charged, exact history/head/replay/conflicts, legal maximal/empty pages, current shared-scope grants, held stdin and partial-output/native-close recovery.

Run `cargo test -p taviolo-runtime --test discovery_pages --locked --offline` and the migration unit suite. Native fixtures cover independent counts, bounds, current scopes, immutable history, rollback, lost replies, concurrent writers, stored-tip consistency, cancellation and owned process recovery. Genuine17-to18 migration preserves all earlier metadata, pinned source history, native files, ledgers and sequences through failure/idempotence and old-manifest refusal. See the [page contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/acquisitions/cycles/README.md#bounded-page-observations).

## Documentation development

The documentation package has its own manifest, configuration and lockfile. It can be installed without the root package:

```sh
cd docs
pnpm install --frozen-lockfile --ignore-scripts
pnpm dev
```

For validation and static preview:

```sh
pnpm check
pnpm test
pnpm build
pnpm exec playwright install chromium
pnpm test:browser
pnpm preview
```

Browser tests serve the production build, not the development server. The retained Pages host generates Pagefind's full index during that build; use preview to test its search accurately. Shared Fumadocs rendering and search require qualification of the same immutable source commit in the central preview. The source manifest does not establish that result. Keep authored navigation in `meta.json`, use explicit `/taviolo/...` page/asset links, and retain the existing Pages checks until coordinated cutover.

From the repository root, `pnpm --dir docs <command>` runs the same package scripts.

## Installation-owned store

```sh
cargo test -p taviolo-runtime --test live_store --locked --offline
cargo test -p taviolo-runtime --lib persistence::store --locked --offline
```

`StoreOwner::open(root, queue_capacity: NonZeroU16)` synchronously audits current prepared state once and retains the installation's root authority and one writable connection. Use its cloneable `StoreClient` for the existing typed local authority/profile operations. Startup never creates/migrates a database. Replies acknowledge typed operations/transactions; shutdown acknowledges final native closure. No raw SQL/pool escapes, and these privileged local clients authenticate no caller.

The queue is bounded: `Busy` means no admission, while `Unavailable` can follow a committed operation whose output was lost. Inspect or retry the identical key/tuple after any required restart. Unpolled requests have no effects; cancellation after admission cannot abandon SQL/cleanup. Normal `shutdown().await` drains admitted work and acknowledges final closure; dropping the owner or shutdown future signals cleanup without awaiting it. Uncertain transactions or native worker loss require acknowledged connection replacement before later queued work. Failed replacement/close rejects queued work. Client clones cannot prolong root ownership afterward. Unconfirmed establishment/closure or panic fails closed and can retain ownership until process exit.

Eight public cases and seven actual-worker unit cases cover ownership, scope/profile semantics, current-only startup, bounded admission, abandoned delivery, shutdown cancellation, native cleanup and child-isolated retention/recovery. See the [store contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/README.md#installation-owned-store). This is a prerequisite to authentication/session and durable execution work, not a runnable content server.

## Local password credentials

```sh
cargo test -p taviolo-runtime --test local_credentials --locked --offline
cargo test -p taviolo-runtime --lib credentials::tests --locked --offline
cargo test -p taviolo --test local_password_commands --locked --offline
```

`CredentialService` binds an exact local login handle to an existing principal, hashes/verifies with maintained primitives outside the database actor and rechecks the active credential revision after successful verification. Reset/revoke/re-enable during verification invalidates the older observation; library grants remain separate. Shared service clones bound expensive work, and abandoned result delivery cannot free an active work slot prematurely. An authenticated identity observation is not a session or later effect permit.

Offline `set-local-password`, `revoke-local-password` and `inspect-local-password` require current prepared database8 and existing OS authority. Set reads one bounded password line from piped stdin only, never a password argument or config field; terminal input is refused. Exact expected revisions fence changes. Lost output can follow commit: inspect current metadata before recovery rather than automatically advancing the expected revision. Success/error output omits passwords, handles, paths and verifiers.

The actual fixtures include synthetic stored-format compatibility, binding/transition constraints, ignored writes, statement rollback, deferred commit failure, work cancellation/limits and password-reset/revocation/shutdown races. Migration4 preserves the first three migration checksums, principals and profiles. See [credential API and limits](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/credentials/README.md) and [offline input/recovery](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo/README.md#local-password-administration). Network session transport/device/API authentication, network protections and external credential references remain separate work.

## Native authenticated sessions

Run `cargo test -p taviolo-runtime --test local_sessions --locked --offline` and the runtime unit suite. `SessionService` consumes maintained library session identity/lifecycle APIs through the existing owned store. Actual fixtures cover persistence, password-reset/revocation invalidation, independent logout/save races, absolute expiry, current grants, bounded retention/maintenance, collision handling, immutable bindings and fixed statement/deferred-commit errors. Migration5 preserves credentials and migrations1-4. The native interface needs no loopback HTTP; cookie/CSRF/TLS, remote abuse controls and device/API access remain separate gates. See [session semantics](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/credentials/README.md#native-authenticated-sessions).

## Browser session transport

Run `cargo test -p taviolo-runtime --test browser_auth --locked --offline`, the runtime HTTP unit fixtures and the API session/wire suites. `BrowserAuth` drives real native login/cookie replay/logout, discovery, reset/revocation/expiry and safe storage errors through an in-process router. Fixtures cover origin/custom-header/Host/proxy/JSON/body limits and clone-shared rate/concurrency admission; maintained fake clocks and Tokio paused time avoid timing sleeps. Regenerate/review component schemas after DTO changes. Cookie debug sensitivity and fixed metadata protect diagnostics; real-browser qualification remains a separate gate. See [browser mapping contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/http/README.md).

## Native TLS listener

Run `cargo test -p taviolo-runtime --test tls_server --locked --offline` and the runtime HTTP unit suite. `BrowserServer` hosts only native-backed `BrowserAuth` routes over Rustls/Tokio and Hyper HTTP/1.1. Real TCP fixtures use generated certificates with normal trust/hostname verification; they exercise login/logout/revocation, plaintext denial, parser/router bounds, capacity recovery, cancellation, graceful drain and separate StoreOwner shutdown. Paused-time duplex cases verify handshake/header/request/drain deadlines without timing sleeps. Tests change no global trust store. Windows connection-refusal observation uses a bounded deadline appropriate to its TCP behavior.

`TlsIdentity` checks bounded regular-file PEM and certificate/key consistency with maintained safe defaults; operators still provide appropriate chain trust, hostname coverage, renewal and permissions. This adapter does not add a server CLI, full deployment configuration, HTTP/2/upgrades or real-browser cookie qualification. See [native listener contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/http/README.md#native-tls-listener).

## Native verified content

Run `cargo test -p taviolo-runtime --test verified_content --test content_recovery --locked --offline` and the runtime content unit tests. These cases use synthetic bytes and controlled local sources; never load-test public sites. They cover actual stored/offline bytes, corruption/truncation, deduplication, cancellation, root ownership during native work, prepared recovery and owned child termination. Unit cases inject partial-write/sync failures and abandoned result delivery. A physical full-disk or power-loss campaign remains separate qualification.

The Windows special-file gate must list exactly one test and then execute it:

```sh
cargo test -p taviolo-runtime --test content_recovery --locked --offline -- --ignored --exact windows_native_content_symlink_is_rejected --list
cargo test -p taviolo-runtime --test content_recovery --locked --offline -- --ignored --exact windows_native_content_symlink_is_rejected
```

This requires file-symlink creation privilege; do not silently skip it or change system settings to manufacture a local pass. CI runs it alongside the existing state/source-key cases. Unix includes native file/directory symlink and bounded-child FIFO cases in the normal suite. See the [native storage ADR](/taviolo/decisions/native-verified-content) and [API contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/content/README.md). The controlled producer fixture does not establish production HTTP connection policy.

### Native HTTP acquisition

Run `cargo test -p taviolo-runtime --test http_acquisition --locked --offline` and the runtime source/persistence unit suites. Controlled local HTTP/TLS and DNS fixtures exercise actual native acquisition, source-offline reads, original-intent binding, normal TLS trust/hostname/expiry, IPv6, redirects, malformed framing, byte ceilings, held-reader backpressure, overload, deadlines, cancellation and current-grant revocation. No public source is load-tested. The source owns and joins networking; blocking file work uses the existing native storage boundary. Streaming partials remain retained and charged; automatic dispatch, total quotas and endurance remain separate gates. See the [HTTP source ADR](/taviolo/decisions/native-http-source) and [component contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/sources/http/README.md).

### Native partial reconciliation

Run `cargo test -p taviolo-runtime --test partial_reconciliation --test content_recovery --test http_acquisition --locked --offline` and the content/migration unit suites. Fixtures cover actual interrupted HTTP retry, same-attempt exclusion while unrelated work continues, retained byte admission, historical replay, cancellation/grants/budgets, bounded prior-run recovery without source keys, failed transactions and abandoned replies. Owned children are killed and reaped before/after retirement; files and accounting are checked after reopening. Migration fixtures preserve historical v8 metadata/key/ciphertext/checksums and verify old-manifest refusal. Current-format assertions expect10; future-format fixtures expect11. No prior migration is rewritten. This does not certify power loss or capacity. See the [recovery ADR](/taviolo/decisions/native-partial-recovery).

### Explicit native partial cleanup

Run `cargo test -p taviolo-runtime --test partial_cleanup --locked --offline` and content/migration unit suites. Tests exercise archived-stage cleanup alongside a newer live writer and verified asset, once-only admission release, missing/unsafe entries, revoked grants/key loss, bounded recovery, immutable receipts and confirmation rollback. Windows additionally tests a real deny-delete-sharing handle; Unix tests symbolic/hard links and directories. Unit fixtures inject directory-sync failure and abandoned replies, then kill and reap owned children at retirement, intent, removal and confirmation checkpoints. Migration9-to10 preserves historical source/key/receipt/counter/checksum data; older manifests refuse the new format. See the [cleanup ADR](/taviolo/decisions/native-partial-cleanup) for the protected-root boundary and unperformed physical quota/power-loss qualifications.

### Bounded acquisition admission

The HTTP suite also checks `stopped_receipt_releases_request_capacity_before_producer_frame_returns` in the runtime unit tests and `shared_worker_fixture_parent_failure_cannot_strand_readers` in the integration tests. A stopped request releases its transport capacity before its receipt is observable. The owned-child regression checks that a parent assertion cannot strand readers during fixture unwind. Keep the admission, backpressure and cancellation assertions; a hung platform job needs diagnosis before another publication attempt.

Run `cargo test -p taviolo-runtime --test acquisition_selection --test acquisition_attempts --locked --offline` and the runtime/store unit suites. Fixtures exercise host/byte/slot deferral without claims, finite cursors under new arrivals, corrupted input, concurrent selection, current grants, missing keys, clock/incarnation fences, ignored/failed transaction writes, abandoned replies and owned process-kill recovery. The synthetic 50,000-row corrupt-input fixture tests bounded packets; it is not a useful-throughput or subscription-capacity benchmark. The pinned query-plan diagnostic observes the existing due index without sorting, independently of transport speed. See the [admission ADR](/taviolo/decisions/bounded-acquisition-selection) and [native contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/persistence/acquisitions/README.md#bounded-admission-selection). Advance/reset cursors deliberately and preserve unknown-outcome reservations.

### Joined native HTTP execution

Run `cargo test -p taviolo-runtime --test http_execution --locked --offline` and the runtime execution unit suite. Fixtures cover real HTTP-to-native/offline assets, actual context reuse, renewal during held native work and full output, busy renewal recovery, host/byte deferral, source failure isolation, output backpressure and owned shutdown. Startup, handoff, native panic, duplicate completion and bounded-child coordinator unwind are checked separately. A real child is killed and reaped during streaming; explicit prior-run recovery preserves its bytes and accounting. No public website is load tested. These checks do not certify capacity, hardware power loss, quotas or adaptive scheduling. See the [execution ADR](/taviolo/decisions/joined-http-execution) and [native contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/execution/README.md).

### Native content commands

Run `cargo test -p taviolo --test content_commands --locked --offline`, CLI input units, runtime execution units and `acquisition_selection`. Real local TCP/child fixtures check target isolation, grants, signed-looking private input, source-offline replay/read/verify, corruption, byte limits, HTTP429/no retry, truncation, killed work and explicit retained recovery. Unix exercises real SIGINT and `/dev/full` stdout; Windows console-event delivery remains separate manual qualification. The owned completion-close child proves shutdown cannot lose its wakeup to a closed receive guard. Do not increase timeouts to hide that race. See the [CLI commands](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo/README.md) and [host ADR](/taviolo/decisions/native-content-commands).

## Keep changes reviewable

Run the relevant lint, tests and build before a commit. Add repeatable tests for new behaviour and error paths. Record actual results; do not infer runtime compatibility from dependency names or directory placeholders.

Keep domain policy independent of runtime/UI frameworks. Adapters do not bypass authorisation, retention or durable execution semantics. Public APIs and migrations need reviewed compatibility together.

Never commit credentials, personal content, private service responses or machine-specific configuration. Source, useful technical guides, tests and safe fixtures must remain usable without private tooling.

## Licensing and reporting

Original code and documentation are licensed under [Apache 2.0](/taviolo/licenses/taviolo-Apache-2.0.txt), including commercial use. Contributions intentionally submitted for inclusion follow its section 5 unless explicitly stated otherwise; contribute only material you have the right to license and identify any third-party terms. Contributors retain their copyrights.

Redistributed covered copies and derivatives must follow section 4: provide the licence, identify modified files and retain applicable copyright/attribution notices. Preserve the Greyfoundry credit and original source link in [NOTICE](/taviolo/licenses/taviolo-NOTICE.txt), including when a fork is renamed or maintained in another repository. This is standard Apache notice retention; it does not impose extra UI branding or claim control over a completely independent rewrite.

Third-party dependencies and assets keep their own licences and notices. The documentation distribution includes matching copies of the project's full licence and notice.

Report vulnerabilities through [the repository security policy](https://github.com/greyfoundry/taviolo/blob/main/SECURITY.md), not a public issue containing sensitive details.

Source policy uses the same local owner. Run the runtime unit and `http_acquisition` suites for durable feedback, checked clear, redirect isolation and process-kill recovery. The CLI also provides `list-source-cooldowns --config operator.json --after-cooldown 0 --limit 32` and `clear-source-cooldown --config operator.json --cooldown COOLDOWN_ID --expected-revision REVISION`. Inspect the current revision before clearing; unknown output must never trigger an automatic revision advance. These trusted local operations authenticate no remote client. See the [source policy decision](/taviolo/decisions/persistent-source-cooldowns) for scope, limits and remaining recovery gaps.

## Canonical catalogue item SDK

The current native StoreClient registers and reads canonical catalogue metadata through `register_source_item`, `find_source_item`, `inspect_content_item` and `inspect_source_item_identity`. Supply existing authorized source handles and exact bounded `SourceItemIdentifier` values. Matching provider-native identities from channel/playlist sources in one principal/library/adapter-account namespace share a logical item and provider mapping while retaining separate immutable source links. Different scopes/namespaces and distinct case or Unicode bytes remain distinct. Lookup may find a canonical identity without provenance for the addressed source; it does not register an observation.

Logical item IDs, provider identity IDs, jobs and byte hashes are distinct. Native registration times do not stand for publication, discovery or completion. Repeat the exact source/item tuple after lost output; original IDs and provenance survive restart and later registrations. All operations recheck current grants and require explicitly prepared database25. They create no source key, job or network effects. There is no new CLI/wire resource or alias reconciliation editor in this slice; recurring-interest/pending observations and canonical admission are next integration work.

Run `cargo test -p taviolo-runtime --test catalogue_items --locked --offline` and the adjacent `catalogue` plus `persistence::migrations::catalogue_upgrade` unit tests. Fixtures cover native scope/namespace binding, retained identities, atomic rollback/uncertain commit, dropped replies, caller-held transactions and real owned process recovery. Migration20 preserves genuine19 native rows, composite profiles, source/page/charge history, earlier ledger/sequence values and original files, with failed-DDL/idempotence/old-manifest checks. Published migrations1–19, earlier native fixtures and dependencies stay unchanged.

## Recurring-interest desired policy SDK

The native StoreClient now exposes `revise_recurring_interest`, `find_recurring_interest`, `inspect_recurring_interest` and `explain_recurring_interest`. An interest is a separate scoped identity following one immutable stable source; multiple interests on that source retain independent keys and histories. Supply an exact same-library named-profile reference, explicit administrative enabled intent and a sparse subscription discovery patch. Same-target identical retry returns the original snapshot after later heads; another desired body conflicts. Alias rebinding never retargets old interest/source policy history.

Explanation uses the existing profile/core resolver, complete explicit fresh defaults and group/operation layers, stored subscription overrides and fresh independent bounds. Desired revisions do not persist grants or current operator limits. Each discovery field keeps its actual origin. Exact named references do not follow the latest profile head; legacy/sparse references retain discovery omission. An explanation remains a current copied observation, not permission or a persisted job plan. Current download grants and explicitly prepared database25 are required for every operation and replay.

Run `cargo test -p taviolo-runtime --test recurring_interests --locked --offline` and the adjacent `interest` unit/migration cases. Fixtures cover full desired-body conflicts, scope/profile bounds, actual native constraints, failed/ignored writes, uncertainty, dropped replies, held transactions and owned process recovery. Genuine20 preparation preserves old native/profile/source/page/charge/catalogue rows, files, ledgers and sequences, with failed-DDL/idempotence/old-manifest checks. Earlier published SQL, dependencies and the original native fixture stay unchanged.

Administrative disable is desired policy, not cancellation or a backend pause. These methods create no source key, job, timer or network request. Pending observations, effective work snapshots, canonical-item admission, provider continuation and automatic recurring dispatch remain integration work; there is no new CLI or public wire resource in this slice.

## Recurring cycle discovery-policy snapshots

`bind_recurring_cycle_policy` and `inspect_recurring_cycle_policy` use the existing StoreClient/acquisition transaction. Supply an existing empty open cycle, current enabled exact interest revision, explicit recurring or initial-backfill budget purpose, optional historical alias reference and complete context. The cycle limit must equal the resolved admission budget; disabled initial backfill refuses, and one initial-backfill plan is retained per interest lifetime. This does not create a cycle or certify a timer/due-time trigger.

The original interest/profile, context, actual discovery policy, origins, bounded lineage, scalar facet and source pin remain immutable after later heads, disable and closure. Repeat the complete identical input after lost output, or inspect the old record. New preferences do not silently reinterpret history; every operation still requires current grants and explicitly prepared database25. Recorded ceilings are observations, not future effect permission or a full job/resource plan.

Reserved interest-bound cycles reject manual page/admission writes with `RecurringCycleInterface` before key access; native guards enforce that mode boundary. Existing manual cycles retain their contracts. Actual coupled pending pages, canonical selection/admission and owned recurring dispatch remain integration work. The snapshot methods create no key, job, source request or timer and add no CLI/wire resource.

Run `cargo test -p taviolo-runtime --test recurring_cycle_policy --locked --offline`, the adjacent `recurring_policy`/`cycle_policy` unit and migration cases, and retained cycle/page/interest/profile suites. Native tests cover atomic source/snapshot rollback, ignored writes, uncertain commit, dropped replies, held transactions, exact alias history and process recovery. Genuine21 upgrade tests preserve prior rows, original files, ledger and sequences through failure/idempotence/old-manifest refusal. Published SQL, dependencies and the original native fixture remain unchanged.

## Compound recurring discovery and admission

`record_recurring_discovery_page`, `inspect_recurring_discovery_page` and `inspect_recurring_discovery_page_head` compose catalogue identity/provenance, complete pages and indexed pending observations through the existing StoreClient acquisition transaction. Supply a bound policy cycle, exact local retry/predecessor keys, observation time/end and at most256 distinct provider identities with eligibility and optional publication time. Reviewed aliases preserve every raw observation while sharing one logical candidate. Current identity eligibility aggregates to eligible if any is eligible, otherwise unknown if any is unknown, otherwise ineligible. Source absence/exhaustion is no withdrawal; publication may remain unknown.

`inspect_recurring_pending` traverses uncharged logical candidates, including unknown/ineligible ones, using a finite opaque native highwater/keyset cursor. Returned values are current copied metadata rather than a multi-request snapshot. `inspect_recurring_candidate` reads first/last history and the original permanent interest/item charge. Native first-observation order is independent of source timestamps and catalogue registration time; alias/repeated observations do not duplicate or reorder the candidate.

`admit_recurring_http_item` uses the existing HTTP intent and cycle budget under recorded preferences and fresh hard limits/grants. First admission freezes a finite logical candidate window. Most-recent initial backfill selects its declared latest logical candidates before eligibility/charged filtering, with an independent admission limit; later pages cannot refill that cycle. The recorded order selects the next eligible uncharged item, and the supplied identity must itself be eligible. Global pending capacity is separate. Six discovered items can consume four cycle slots and retain two for a later cycle without rediscovery.

Repeat the full identical page/request tuple after lost output. Original receipts survive later heads, disable and closure; current grants still apply. Disable blocks new effects, and cancellation/failure never refunds or rearms an original charge. The page's `cycle_admission` belongs to that page's cycle; permanent candidate history retains the actual original cycle. Metadata and page replay remain available without source-key access; exact HTTP-intent replay keeps the established key/body verification.

Explicitly prepared database25 is required. Migration23 preserves earlier SQL, native history/files and old policy bodies while extending reserved-cycle mode guards with complete canonical page/charge evidence. Legacy manual interfaces keep explicit refusal for these cycles and retain historical manual behavior. This is trusted native SDK integration with no new CLI/wire surface, second owner/queue or network worker. Provider continuation/completeness, trigger admission, explicit withdrawal/reset/rearm, broader execution/resource plans and owned recurring dispatch remain integration work.

## Bounded feed source adapter

`adapters::sources::feeds::parse_feed` accepts supplied document bytes, an absolute HTTP(S) document address and explicit validated `FeedLimits`. Inspect every returned `FeedEntry` identity state before attempting a canonical page: missing/unsupported IDs are explicit unresolved observations, never title/link/hash-derived identities. Entries preserve source order, publication raw/known/unknown state and all bounded enclosure choices. Native consumers must validate timestamp/order semantics; no publication or eligibility is inferred from feed order, updated time or a discovery clock.

The supported extraction contract is UTF-8 XML1.0 RSS2.0 and exact-namespace Atom1. Pinned quick-xml0.43.0 supplies namespace-aware events and checked attributes; existing URL/time/httpdate libraries supply base resolution and recognized dates. Default quick-xml features are disabled; only the existing pinned time library's parsing feature is added. Keep declared body/entry/depth/text/attribute/representation/address limits finite and retain fixed error diagnostics. Older SQL1–23, native fixtures, core dependencies, API resources and production CLI behavior remain unchanged.

Representation and next-link addresses are private source data, separate from canonical IDs and local retry/page keys. `FeedAddress` is redacted and non-Clone; explicit exposure or consuming `into_source_uri` prepares a value for trusted composition without fetching or granting it. Do not log exposed values. A missing next link does not prove source exhaustion. Durable source resolution/checkpoint and owned recurring effects must integrate with the existing compound page/HTTP admission transaction before restart-safe provider orchestration can be claimed.

Run `cargo test -p taviolo-runtime --test feed_discovery --locked --offline` through the ordinary test entry point. Fixtures are owned literal feed/media metadata and make no external request. Continue the existing native-first source and execution architecture; parsing adds no worker, timer, queue or persistence owner.

### Final retrieval location for feed bases

After `HttpSourceOwner::read`, use `HttpRead::take_response_location` once to retain the private final accepted target as an owned redacted `SourceUri`. Consume the document's explicit EOF and successful stopped completion, then pass that retained URI's explicit private exposure to `parse_feed` as its document address. Relative enclosure/navigation resolution must use the actual final retrieval address after redirects. The reader transfers data rather than permission or a source-completeness fact; keep exposed values out of logs and public DTOs.

Copy response/completion metadata stays URI-free. Taking the location consumes no body bytes and preserves unread-finish rejection, cancel/drop acknowledgement and owner shutdown/join. Run `cargo test -p taviolo-runtime --test http_acquisition --locked --offline`, including the four location cases, and retain the feed/execution suites. Owned fixtures cover direct and multihop responses, a different explicitly allowed final origin, private diagnostics and correctly resolved media reads. No new dependency, database format, worker, scheduler, CLI or public wire resource is added. Durable source resolution/checkpoint and owned recurring effects remain the next integration work.

## Complete source material and original resolved charges

The native source SDK uses the same StoreOwner/queue/acquisition transaction. `record_recurring_source_page` accepts a complete canonical page plus explicit adapter/version, private original document/navigation and every raw observation’s publication/ordered representations. Resolve missing or unsupported provider identities explicitly before committing a complete page. Use the bound stable source’s configured namespace; never infer a global feed namespace or semantic identity from URLs, titles or byte hashes. Native page retry keys/positions remain unrelated to provider continuations.

The finite ceilings are256 raw observations,16 representations each,4096 publication-text bytes,512 media-type bytes,32768 serialized bytes per protected value and1MiB total serialized page material. Context and JSON escaping count toward encoded limits. Values are never truncated. Source mode requires complete companions and cannot be retrofitted onto an already used legacy cycle. `inspect_recurring_source_page` needs current grants but no key; explicit private document/representation resolution and exact full private retries require the original owned acquisition key. Public metadata/Debug/errors expose no private address.

`admit_recurring_source_http_item` accepts an explicit `SourceRepresentationRef`, request key and positive native HTTP limits. The existing canonical admission authority derives item/identity and original HTTP input from saved material, applies current enabled intent/grants, fixed window, fresh policy/capacity limits, and commits the source link, permanent charge, original job/input and cycle counter together. A stale original observation is inspectable but cannot silently supply a fresh job. An original receipt still replays after cancellation, disable and closure with exact original intent; choosing another rendition or changing the request does not retarget it. Declared length/type are unverified. Expired-address reconciliation and full source-run/attempt planning remain explicit later work.

Run `cargo test -p taviolo-runtime --test recurring_source_material --locked --offline` and adjacent `material`, `source_material` and retained pending/HTTP/feed/execution tests. Owned fixtures cover real feed fetch/final base/parser, durable six/four/two admission after reopen without rediscovery, native media execution and actual bytes after source stop/store closure. Full tuple conflicts, finite boundaries, failed/ignored writes, uncertain connection replacement, accepted abandoned replies, held rollback, key loss/current grants and actual process kill have separate cases. A genuine23 fixture preserves prior rows, ledger/sequences and original files through failed-DDL/idempotence/old-manifest refusal. Database24 preserves published SQL1–23, original native fixtures, frozen dependencies and API/CLI command surfaces. Automatic recurring effects and final release acceptance remain open.

## Declared feed configuration SDK

After explicit database25 preparation, the existing StoreClient can append `FeedSourceConfigurationInput` through `revise_feed_source_configuration`. Supply the stable `DiscoverySourceId`, exact expected predecessor, private initial `SourceUri` and validated `FeedLimits`. An identical full retry returns the original immutable revision even after later heads; a changed address or any bound conflicts. Native configuration references are scoped positions, not portable effect capabilities.

`inspect_feed_source_configuration` and `inspect_feed_source_configuration_head` copy metadata without reading a private body or key. `resolve_feed_source_configuration` explicitly resolves an exact original private input using the existing owned source key. Current source grants and operator permission still apply. Source identities and mutable aliases remain independent. Editing desired input starts no request, timer, cycle or job and cannot retarget existing work. Durable discovery-run/trigger composition remains subsequent integration work.
