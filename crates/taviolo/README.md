# Taviolo entry points

Thin composition for local operator administration, one-shot native content commands and explicit foreground TLS hosting. It depends on runtime APIs, not SQLx, a second domain model or a scheduler. Only `serve-browser` opens an incoming listener.

## Foreground browser host

`serve-browser --config operator.json` uses an already-prepared, exclusively
available state root. Prepare state and administer local accounts/grants through
the existing explicit commands first. Hosting creates none of them and starts
no acquisition or recurring worker. While running, this host owns the root;
separate offline commands cannot administer that same root concurrently.

Supply one complete JSON object through **piped stdin**, followed by EOF, with
at most 8192 raw bytes including whitespace. All fields below are required;
unknown fields, unsupported versions and incomplete documents are refused.
Keep the recipe in operator-controlled private storage rather than command
arguments or shared logs. It contains identity file paths, never inline keys.
For example, a POSIX operator can pipe their private file into the command:

```sh
cat private-host.json | taviolo serve-browser --config operator.json
```

```json
{
  "schema_version": 1,
  "address": "127.0.0.1:8443",
  "canonical_origin": "https://taviolo.example:8443",
  "certificate_chain": "/absolute/operator/certificate-chain.pem",
  "private_key": "/absolute/operator/private-key.pem",
  "password_workers": 1,
  "session_lifetime_seconds": 3600,
  "requests_per_minute": 60,
  "max_in_flight": 8,
  "max_connections": 8,
  "composition": { "kind": "session" }
}
```

Use absolute identity paths native to the current platform. The existing TLS
loader validates the selected PEM identity before native state is opened;
there is no cleartext fallback or automatic certificate provisioning. The bind
address is numeric and explicit. The canonical external HTTPS origin is
independent: a numeric address or port zero does not create a usable DNS name,
certificate, proxy configuration or browser origin. The operator owns those
deployment prerequisites. No forwarding-header trust is added.

Use `{"kind":"http_queue","operator_permits":true}` (or explicit `false`)
to select queue and job observation routes. This enables the existing route
composition, not library permission. Current authenticated identity and grants
are still required. `session` selects only the existing session composition.
Nonzero resource budgets and whole-second session lifetime retain the SDK's
existing constructor bounds; there are no listener, origin or budget defaults.

The only successful startup line is `browser service ready: <bound-address>`
on stdout, flushed after binding and signal registration and before serving.
It discloses the explicit actual address, not the recipe or identity paths.
Readiness output failure closes the listener and acknowledges store closure
before returning an error. Diagnostics are fixed categories. Exit codes are
0 after ordinary acknowledged stop, 1 for an operational failure, and 2 for
invalid command grammar.

Unix SIGINT/SIGTERM and Windows CTRL-C/CTRL-BREAK request ordinary foreground
shutdown. Owned network work ends before acknowledged store shutdown. Forced
termination, process crashes or unwinding give no successful acknowledgment;
connection closure does not prove admitted work did not commit. Existing
password-worker cancellation/join limits remain unchanged. Signal registration
is process-wide and can outlive the receiver; embedded callers should use the
signal-free `serve_browser_until` SDK entry point with their own stop future.
This command is developer composition, not complete client, service-manager,
installer, minimum-OS, physical-device or production-release qualification.

## Native content commands

Prepare state and provision a local scope using the commands below. Then explicitly grant download authority; fetching never grants it implicitly. Replace the numeric IDs below with the actual provisioned principal/library. Catalogue read authority remains separate.

```sh
taviolo grant-local-download --config operator.json --principal 1 --library 1
taviolo fetch-http --config operator.json --principal 1 --library 1 --request-key download-1 --max-bytes 104857600 --max-temp-bytes 1073741824
taviolo inspect-http --config operator.json --principal 1 --library 1 --job 1
taviolo cancel-http --config operator.json --principal 1 --library 1 --job 1
taviolo list-http --config operator.json --principal 1 --library 1 --after-job 0 --limit 32
taviolo verify-asset --config operator.json --principal 1 --library 1 --asset 1
taviolo read-asset --config operator.json --principal 1 --library 1 --asset 1
taviolo recover-http-partials --config operator.json --after-job 0 --limit 32
taviolo retry-http-partials --config operator.json --after-job 0 --limit 32 --not-before 0
taviolo recover-prepared-assets --config operator.json --after-job 0 --limit 32
taviolo list-retained-partials --config operator.json --after-stage 0 --limit 32
taviolo cleanup-retained-partial --config operator.json --stage STAGE_ID
taviolo list-source-cooldowns --config operator.json --after-cooldown 0 --limit 32
taviolo clear-source-cooldown --config operator.json --cooldown COOLDOWN_ID --expected-revision 1
taviolo revoke-local-download --config operator.json --principal 1 --library 1
```

Supply exactly one UTF-8 HTTP(S) URL through **piped stdin** to `fetch-http`, optionally ending in LF or CRLF. Terminal URL input is refused; the bound is 8192 bytes before the line ending. Avoid source URLs in shell history, arguments or shared logs. Supply piped stdout to `read-asset`; check its exit status and stage output if you need atomic export. Reads pre-verify and stream bounded chunks with final verification; output/storage failure can still leave partial stdout. No downloaded content is executed.

Fetch prints/flushes a safe job ID before transfer and claims only it. Repeat the same scope/key/URL/file limit after lost output. A completed replay verifies its stored asset offline and returns the original metadata without connecting; changed input conflicts. Active/reconciling/failed/cancelled jobs require explicit recovery. Errors preserve partials and reservations, never silently delete or redownload them. Asset output contains ID, byte length and SHA-256; diagnostics omit source/pin/root/raw I/O.

`cancel-http` requests the existing durable cancellation policy for exactly one own-scope job, using the current download grant. A queued job becomes cancelled, an active attempt records cancellation, and terminal outcomes remain unchanged. The command reports the observed state after acknowledged store closure. It starts no source and requires no source key; it confirms neither physical stop nor release of slots, bytes or retained partials. Inspect and reconcile retained work explicitly. Repeating the same job after lost output is safe. A separate command cannot bypass an active store owner; use the running command's interrupt mechanism when it owns the root.

`list-http` observes the current own-scope queue using the same current download grant. It returns at most `--limit` entries (1..255), in ascending local job-ID order, strictly after `--after-job`; use `0` for the beginning. Each entry shows safe state, attempts and maximum-byte metadata. A damaged record is reported as blocked and still consumes one page position. `next-after-job` is the last returned ID only when another row existed during that read; `0` marks the end observed now. Save the last returned ID yourself if you want to check for later arrivals after reaching the end. Pages are live observations, not a multi-page snapshot; later admissions and state changes can appear between requests. The command reads no stdin or source key and does not claim work, alter jobs, retry, delete bytes or release reservations. It respects the existing exclusive store owner. Output can be partial on failure; discard that page and repeat the same cursor after any required restart.

`--max-bytes` bounds file bytes. `--max-temp-bytes` admits active plus retained maximum reservations, including small retained files charged at their conservative maximum. These are logical ceilings, not free-space or OS quotas. A fetch uses one native context within every nonzero bootstrap parallelism ceiling and makes one attempt. Relevant HTTP feedback persists a cooldown; it does not automatically retry or schedule another attempt.

Default networking permits public HTTP on port 80 and HTTPS on port 443 with actual-endpoint policy and normal TLS. A trusted operator can add one exact origin/numeric binding using `--pin-origin http://content.example:8080 --pin-address 192.168.1.20`. Pins reject credentials/paths/queries and cannot authorize metadata/link-local destinations. HTTPS still requires a trusted hostname/chain. No insecure-TLS, shell hooks or ambient credential/proxy inheritance is added.

Fetch registers Unix SIGINT/SIGTERM or Windows CTRL-C/CTRL-BREAK streams before claims. It requests stop and actually joins owned work before store shutdown; interrupted work exits 130 while a verified commit wins an interrupt/completion race. Signal handlers can remain process-wide until exit; the SDK default installs none. Actual Windows console-event delivery remains a separate manual qualification. No timer certifies termination of wedged OS file I/O.

`recover-http-partials` explicitly retires a bounded window of stopped prior-owner streaming attempts as failed, preserving bytes and charge. `retry-http-partials` instead requests an absolute UTC retry time using `--not-before`; `0` requests immediate eligibility. It checks current download authority and preserves the original attempt budget, cancellation and exhaustion rules. The output reports actual resulting states and retained charges. Neither command starts a transfer or resumes partial bytes. A later explicit fetch of the original scope/key/input can execute eligible work.

Choose retry before terminal failure retirement. A previously retired Fail, cancelled or exhausted outcome is not rearmed by another batch. A zero count may mean an earlier operation already committed; it does not prove a retry was scheduled. Inspect the original job instead of automatically creating a different request key. Manual retry times remain subject to persisted source cooldowns.

`recover-prepared-assets` verifies sealed or published prior results and commits only verified content, without source input or networking. This installation-owner recovery does not need a new download grant; asset reads still require catalogue authority. Corrupt or unsafe files remain blocked and preserved. A verified existing identical blob can supply recovery without trusting a corrupt staged copy.

All three recovery commands take `--after-job 0` initially and `--limit 1..255`; continue with the reported cursor, including past blocked entries. They report bounded summaries and per-job blocks. Output can fail after commits: inspect original jobs or replay their original fetch keys to recover metadata without duplicating completed downloads. These recovery commands delete no files. Unconfirmed store closure requires process restart. Local IDs and OS administration authenticate no remote caller.

`list-retained-partials` inspects bounded retirement history. Start with `--after-stage 0`, then pass the last reported stage ID and a limit of 1..255. Stage IDs contain exactly 32 lowercase hexadecimal digits and cannot be all zero. Entries report job/generation, historical reservation, currently retained charge and cleanup state (`Unrequested`, `Pending` or `Confirmed`). Confirmed history remains available for pagination; metadata does not prove a file is present or measure its size. Unknown or foreign cursors fail rather than restarting at the beginning.

`cleanup-retained-partial` permanently removes the one retired partial selected by `--stage`; replace `STAGE_ID` above with an ID from that installation's history. It requires no source key or user download grant and accepts no path. Active, prepared and completed content is excluded. The [native cleanup protocol](../taviolo-runtime/src/content/README.md#explicit-partial-cleanup) commits intent before deletion and confirms absence before releasing the reservation once. A failure leaves the charge pending. Output can fail after confirmation: replay the exact stage ID. A reappeared confirmed name is preserved and reported as an integrity error. Success reports historical namespace cleanup, not newly freed physical space. There is no automatic sweep.

Build/run this developer binary with `cargo run -p taviolo --locked --offline -- ...` after fetching the graph. Installer/distribution and content listener remain separate work. See the [native host ADR](../../docs/src/content/docs/decisions/native-content-commands.md).

`list-source-cooldowns` inspects bounded policy history, including cleared entries. Start with `--after-cooldown 0`, then use the reported cursor with `--limit 1..255`. IDs are nonzero 32-character lowercase hexadecimal installation-local selectors. Entries reveal local authority IDs, scope, revision, last response job/generation/status and UTC deadline or manual pause; they contain no source URL or hostname. Unknown or foreign cursors fail.

`clear-source-cooldown` requires the exact revision just inspected, from 1 through 9223372036854775806. It increments the revision and clears that restriction without changing jobs, grants, leases, files or charges. Keyless metadata administration never restores source keys. Output can fail after commit: inspect the current entry before deciding on another clear; never automatically advance the expected revision. A genuinely new response can impose another restriction. This is trusted local administration, not a remotely authenticated endpoint. See the [source policy ADR](../../docs/src/content/docs/decisions/persistent-source-cooldowns.md).

## Commands

From the repository root, after fetching the pinned toolchain and locked graph:

```sh
cargo run -p taviolo --locked --offline -- --help
cargo run -p taviolo --locked --offline -- check-config --config operator.json
cargo run -p taviolo --locked --offline -- prepare-state --config operator.json
cargo run -p taviolo --locked --offline -- provision-local-scope --config operator.json --request-key primary-scope
cargo run -p taviolo --locked --offline -- revise-local-profile --config operator.json --library 1 --profile-key normal --expected-revision 0 --parallelism 3
cargo run -p taviolo --locked --offline -- explain-local-profile --config operator.json --library 1 --profile-key normal --revision 1
cargo run -p taviolo --locked --offline -- explain-local-profile --config operator.json --library 1 --profile-key normal --revision 1 --parallelism 2
```

Create the explicit UTF-8 JSON file using the [bootstrap format](../taviolo-runtime/src/configuration/README.md). No file is discovered automatically and no environment/default configuration is merged. Source paths use native OS strings; relative source paths use the current directory, independently of the required absolute state root.

`check-config` only loads/validates the bounded regular file. It does not create a state directory, acquire `instance.lock`, open SQLite or enforce the configured ceiling.

`prepare-state` validates the entire configuration first, then calls the existing synchronous [preparation API](../taviolo-runtime/src/persistence/README.md). The selected trusted, stable local root must already exist. This can create/audit/migrate the initial state database and returns copied schema/SQLite observations only after acknowledged connection closure. It does not start a service or expose a live pool.

`provision-local-scope` validates its explicit retry key and the complete configuration, then atomically creates one local principal/library/catalogue-read grant and retry receipt. The root must already exist; the store can be prepared/upgraded. Success prints only copied local principal/library IDs after acknowledged closure, not the key or state path.

Choose a case-sensitive key of 1-64 ASCII letters, digits, `.`, `_` or `-`; repeat the **same key** to recover the same pair after an uncertain result. Repetition never restores a revoked grant. A different key creates another scope. IDs are database-local handles, not credentials, authenticated accounts or global/wire identifiers. Database schema 19 is separate from JSON configuration schema 1.

Commit can precede an output or close failure. After any required restart, retry the same root/key; do not change keys, delete receipts, reset identity allocation or remove state files as recovery. The runtime's exact permission-check/revoke operations are trusted-local library APIs, not additional CLI commands or remote authorization endpoints. See [authority semantics and limits](../taviolo-runtime/src/persistence/README.md#trusted-local-authority).

`revise-local-profile` appends one immutable desired parallelism revision in the selected existing library and case-sensitive profile key. Use the library ID returned by provisioning; `1` above is illustrative. Expected revision `0` addresses revision1 of an absent chain. Subsequent edits supply the observed head. An identical target/payload retry returns its original revision even after later edits; different contents or stale/gapped edits conflict. Storage can accept a preference above the current ceiling because it is not execution permission.

`explain-local-profile` reads exactly the supplied revision and validates the stored value or explicit `--parallelism` replacement against the current configuration ceiling. It never selects an implicit latest revision, clamps a value or rewrites history. Both commands require an existing fully prepared current database schema; they do not initialize or migrate state. Profile keys have the same ASCII alphabet/length bounds as provisioning keys, but identify independent library-scoped revision chains.

Numeric arguments use canonical ASCII decimal with no signs, whitespace or leading zeros; only an expected revision can be `0`. Libraries and stored revisions are positive signed 64-bit local values; expected revisions must leave room for a successor; parallelism is1..65535. Invalid syntax returns2; well-shaped out-of-range values return1. Success prints only revision/value/source/current-ceiling observations after closure, never the profile key or paths. After output/commit uncertainty and any required restart, retry the **same library/key/expected revision and desired value**, rather than creating a new edit. See [profile recovery and trust](../taviolo-runtime/src/persistence/README.md#immutable-local-profile-revisions).

Exit status 0 means success/help, 2 means invalid command syntax, 130 means an observed interruption of HTTP execution, and 1 means a loading/validation/preparation/output failure. Syntax, input and preparation errors produce no success output; messages omit supplied paths/values and raw error sources. Help never loads configuration. An output-write failure is reported without a panic or raw I/O detail.

Unconfirmed connection establishment/closure can retain authority until the command exits. Never delete the lock, database or sidecars to bypass ownership. The command has no automatic alternate source/root or in-memory fallback.

## Stored profile inheritance

Prepare the current database first. Sparse behavior revisions share the same library/key/revision identity as legacy profiles:

```sh
taviolo revise-local-profile --config operator.json --library 1 --profile-key parent --expected-revision 0 --parallelism 5
taviolo revise-behavior-profile --config operator.json --library 1 --profile-key child --expected-revision 0 --parallelism inherit --parent-profile parent --parent-revision 1
taviolo explain-behavior-profile --config operator.json --library 1 --profile-key child --revision 1
taviolo explain-behavior-profile --config operator.json --library 1 --profile-key child --revision 1 --parallelism 3
```

Schema2 stores an optional nonzero parallelism value and an optional exact same-library parent. `inherit` omits the scalar; omitting both parent flags creates a root preference. The closest named scalar wins. The native explanation uses desired default1, no subscription/group layer, an optional operation replacement and the freshly validated bootstrap ceiling. SDK callers supply their current default/group/operation/ceiling context explicitly. A later parent revision never changes an earlier child's reference. The entire selected chain must resolve even with an operation replacement; at most16 revisions are supported, with bounded cycle/missing/depth diagnostics. Names/IDs are local selectors, not credentials.

Both new commands acknowledge owner closure before returning fixed metadata without profile names or paths. Neither reads stdin, runs a transfer, changes a grant or stores an effective job plan. Saving a desired preference above the current ceiling is allowed; explaining an unusable effective value fails without clamping. After lost output, repeat the same expected target and complete sparse payload, including the exact parent. Changed contents at that target conflict even if they would currently resolve to the same value. A missing parent or excess depth creates no receipt.

Legacy exact schema1 reads and identical historical retries remain valid after schema2 edits. Legacy mutation targeting an existing schema2 conflicts; appending after a schema2 head or explaining a schema2 through the old command requires the behavior-profile operation. There is one immutable revision sequence, with no alternate namespace or silent conversion. Profile schema2, database format19 and bootstrap JSON schema1 are separate version axes. Older binaries refuse the upgraded format; recovery to an older binary requires a consistent pre-upgrade backup, not ledger edits or an in-place downgrade. The saved desired revision/explanation is not later effect permission or execution enforcement.

## Discovery cycle commands

These offline operator commands use the existing scoped SDK and current CreateJob grant. The root must already be prepared/current and exclusively available. Opening or closing a cycle and admitting an item start no download or listener.

```sh
taviolo open-discovery-cycle --config operator.json --principal 1 --library 1 --cycle-key creator-check --item-limit 4
taviolo inspect-discovery-cycle --config operator.json --principal 1 --library 1 --cycle 1
printf '%s\n' 'https://owned.example.invalid/item-1' | taviolo admit-cycle-http --config operator.json --principal 1 --library 1 --cycle 1 --item-key item-1 --request-key item-request-1 --max-bytes 100 --max-attempts 2 --max-pending 1024
taviolo close-discovery-cycle --config operator.json --principal 1 --library 1 --cycle 1
```

Use actual scope/cycle IDs and an authorized source; the example host is fictional. URLs arrive only through bounded piped stdin. The other three commands read no stdin. Keys, URLs and paths are omitted from fixed metadata output, which shows cycle/job IDs, counts, closure, replay and current job state. The pending ceiling is explicit local operator input; it does not grant permission or set executor concurrency.

A four-item cycle admits four distinct items from six. Repeat the original cycle key/limit or exact cycle/item/request/source/limit tuple to recover lost output. Opening with a different limit conflicts; replay never reopens a closed cycle. A cancelled or failed job retains its logical-item charge. Closing stops new item admission without cancelling existing jobs or refunding charges. Use a new cycle key only for a new cycle, never to recover a lost reply.

Canonical argument/range validation precedes configuration/state/source reads. IDs and bytes must fit positive signed local handles. Attempts accept 1..65535; item and pending limits accept positive 32-bit values. Success output follows acknowledged native store closure. The commands queue intents only; execution/recovery remain explicit through the existing native operations. The runtime also exposes exact interval revisions and occurrence-to-cycle commits through its SDK and the interval operators below; these explicit commands do not run a timer. The SDK also records bounded page observations against pinned source provenance and joins current original charges; the page commands below consume those same records without provider continuation fields. Discovery adapters/cursors, backfill, automatic interval/calendar dispatch, wire resources and effective profile-plan composition remain integration work.

## Stable discovery-source commands

These local operator commands consume the existing scoped source-identity SDK:

```sh
taviolo register-discovery-source --config operator.json --principal 1 --library 1 < source-identity.json
taviolo find-discovery-source --config operator.json --principal 1 --library 1 < source-identity.json
taviolo inspect-discovery-source --config operator.json --principal 1 --library 1 --source 1
```

Use actual authorized local scope/handle values. An example `source-identity.json` contains one UTF-8 JSON document:

```json
{"namespace":"example-account","identifier":"provider-source-123"}
```

Register/find require piped input reaching EOF and refuse terminal input. The complete document is bounded to 8192 raw bytes; duplicate, unknown, missing and wrongly typed fields are refused. Namespace uses the existing 1..64-byte ASCII key grammar. Identifier retains 1..1024 UTF-8 bytes, without controls or surrounding whitespace, case folding or Unicode normalization. Trusted adapters/operators supply stable noncredential provider identity, rather than inferring identity from a mutable alias or source address. Keep identity values in an operator-controlled input stream, out of arguments and logs. This is a local operator format, not a stable wire contract.

Registration repeats the exact principal/library/namespace/identifier tuple to recover its original local source ID; different scopes or namespaces remain distinct. Lookup reports `found false` without creating a record. Inspection of an unknown/foreign handle returns the fixed unavailable error and never reads stdin, including an open pipe. All calls recheck the current download grant, respect exclusive store ownership, require already prepared schema23 and return metadata only after acknowledged native closure. They need no acquisition key and start no source or job.

Output shows safe local source/scope IDs and, for registration, replay status; identity values and paths are omitted. A partial/failed output can follow commit: discard it and repeat the identical registration input, rather than inventing another identity. Syntax and scalar-range checks precede configuration and input reads; document validation precedes configuration/store access. Alias history also has the offline consumers below. Immutable cycle-source binding also has offline consumers below; page observation consumers are described below, while automatic provider discovery remains subsequent work.

Run `cargo test -p taviolo --test discovery_source_commands --locked --offline` and the source-input/native command unit tests. Owned fixtures cover restart/exact retry, held stdin, shared scopes, current grant changes, input bounds/private failures and recovery after partial output.

## Discovery-source alias commands

Alias operations reuse the existing immutable SDK history and native owner:

```sh
taviolo revise-discovery-source-alias --config operator.json --principal 1 --library 1 --expected-revision 0 --target-source 1 --observed-at 1700000000 < source-alias.json
taviolo resolve-discovery-source-alias --config operator.json --principal 1 --library 1 < source-alias.json
taviolo inspect-discovery-source-alias --config operator.json --principal 1 --library 1 --alias 1 --revision 1
```

Use actual authorized local handles and an explicit UTC observation time. `source-alias.json` contains exactly `namespace` and `alias`, for example `{"namespace":"example-account","alias":"example-channel"}`. Revise/resolve require piped input reaching EOF; inspection reads no stdin. The shared strict loader bounds the whole document to 8192 raw bytes. Namespace/alias use their existing exact SDK grammars, with no case folding or Unicode normalization, and unknown/duplicate fields are refused. Names stay out of arguments and output. The operator format remains local and prerelease.

`--expected-revision 0` creates an alias observation. Subsequent edits require the exact inspected head; the upper expected value is 9223372036854775806. Targets must be an existing source in the same scope/namespace. Literal `--target-source none` records authoritative unbinding; it is never inferred from an absent lookup or temporary upstream failure. `--observed-at` accepts canonical nonnegative signed UTC seconds and is part of exact retry identity. Historical inspection requires a positive alias handle and revision through 9223372036854775807.

Resolve reports `found false` for an unknown name, while an explicitly unbound name retains its real alias/revision with `target none`. Inspection reads the exact historical revision and reports whether it is the head observed now. Saved output also reports replay status. Output contains only safe local reference/target/time/current metadata; names, namespace and paths are omitted. Every read, edit and old receipt replay still requires current grants and acknowledged exclusive native closure. Metadata requires prepared schema23, no acquisition key and no network.

Repeat the complete original expected revision/name/target/time after lost output, even after later heads. The original receipt may report `current false`; changed contents at that original predecessor conflict. A different current predecessor is a new edit, not recovery. Never automatically advance a stale expected revision. Reassignment/unbinding preserves stable source IDs, old observations and pinned cycle provenance; reading an alias is not later effect permission. Alias commands do not resolve a name again to retarget existing work, create missing sources or change charges.

Run `cargo test -p taviolo --test discovery_alias_commands --locked --offline` and the alias input/CLI unit tests, retaining the stable-source command suite. Owned fixtures cover A-to-B-to-unbound history, exact historical selection/restart/replay, conflicts, shared scopes/current grants, strict private input, open stdin and partial-output recovery.

## Cycle-source binding commands

Pin one already registered stable source to an existing empty open cycle:

```sh
taviolo bind-discovery-cycle-source --config operator.json --principal 1 --library 1 --cycle 1 --source 1 --alias 1 --alias-revision 1
taviolo inspect-discovery-cycle-source --config operator.json --principal 1 --library 1 --cycle 1
```

Use actual authorized local handles. Omit both alias options for explicit selection without alias provenance; otherwise provide both the exact alias handle and positive historical revision. Never substitute a current alias lookup after choosing a source. All handles/revisions use canonical positive decimal through 9223372036854775807 and are checked before configuration/store access. Both commands read no stdin, including terminal input and an open pipe, and print only safe local cycle/source/alias/revision/binding-time metadata after acknowledged native closure.

First binding requires the existing scoped source, matching optional historical alias target/namespace, and an empty open cycle. It refuses retroactive attribution to admitted or closed work. An empty interval-created cycle can be bound without changing its original occurrence, schedule position or cycle limit. Unknown/unbound inspection reports `found false` without creating a binding. These local operator consumers reuse the existing SDK, current grants, prepared schema23 and exclusive native owner; they open no acquisition key and start no network or work.

Binding is immutable. Repeat the identical cycle/source/optional-alias tuple after partial or lost output to recover the original binding and binding time. Identical replay remains valid after admission, cancellation, closure, alias reassignment or unbinding; changed source/provenance conflicts. Every read and replay rechecks current grants. A binding is not effect permission, provider continuation, a profile snapshot, a job or completion receipt. It never retargets queued work, refunds charges or resolves an alias again at effect time.

Run `cargo test -p taviolo --test discovery_cycle_source_commands --locked --offline` and the cycle-source CLI unit tests, retaining source/alias/cycle and runtime SDK suites. Owned fixtures cover exact historical selection, held stdin, changed provenance, retroactive refusal, scope/current grants, original admission charges, interval occurrence preservation and replay after partial output with native root release.

## Discovery-page observation commands

Record a finite page on an existing cycle whose stable source is already bound:

```sh
taviolo record-discovery-page --config operator.json --principal 1 --library 1 --cycle 1 --expected-previous 0 --observed-at 1700000000 --end more < page-observations.json
taviolo inspect-discovery-page --config operator.json --principal 1 --library 1 --cycle 1 --sequence 1
taviolo inspect-discovery-page-head --config operator.json --principal 1 --library 1 --cycle 1
```

Use actual authorized local handles and observation time. The piped document contains exactly `key` and `items`, for example `{"key":"example-page","items":[{"item":"example-item","eligibility":"eligible"}]}`. Each item contains exactly `item` and `eligibility`; eligibility is explicitly `undetermined`, `eligible` or `ineligible`. Retry/item keys use the existing exact 1..64-byte ASCII letter/digit/dot/underscore/hyphen grammar. Supply noncredential logical observations, without addresses, provider continuation/authentication tokens or source fetch input. Keys stay out of arguments, diagnostics and output; retain the original complete input and item-order mapping for recovery. This is a local prerelease operator format, not a stable wire or restore format.

Record refuses terminal input, requires EOF, accepts zero through 256 unique ordered items and bounds the complete raw document to 65536 bytes. Unknown, duplicate, missing or wrongly typed fields and duplicate within-page item keys are refused before configuration/state. Source/alias documents retain their separate 8192-byte bound. All readers consume the extra sentinel byte rather than silently truncate. Flags and canonical numeric bounds precede input/configuration access: previous sequence is 0..9223372036854775806, UTC time is nonnegative signed seconds, and exact inspection sequence is 1..9223372036854775807. Both metadata commands read no stdin, including a held pipe or terminal. Unknown pages/heads report `found false`; a real empty page still has its own positive sequence and `seen 0`.

Repeat the identical cycle/key/previous/time/end/ordered-item/eligibility tuple after partial or lost output, even after later pages, admission, cancellation or cycle closure. Changed contents or predecessor for that original key conflict. Never automatically replace a stale predecessor with the current head; a new key/current predecessor deliberately records a new page. `--end exhausted` is an explicit local adapter observation that stops new pages in that cycle; it is neither permanent source withdrawal nor acquisition completion. `more` alone does not authorize discovery advancement or a provider request. Page position is local receipt sequence, not provider continuation.

Output follows acknowledged exclusive native closure and is bounded to one summary plus at most 256 item lines. It shows safe local cycle/page/source/time/end/current/replay metadata, separate seen/eligible/ineligible/undetermined/admitted counts, current cycle charge/limit/closed observations, and ordered item ordinals with historical eligibility and current original job/charge ordinals or `none`. A later read/retry can update current-head/cycle/charge observations while preserving the original page. Seen items and eligibility are independent of admission; an ineligible or undetermined historical observation can still join an existing original charge. Cancellation preserves that charge. None of these counts means completed or delivered work. Page metadata never creates/refunds a job, retargets a pinned source, resolves an alias again, opens an acquisition key or performs networking. Every new/read/replay operation requires current scoped grants and prepared schema23 through the same SDK/native owner.

Run `cargo test -p taviolo --test discovery_page_commands --locked --offline` and page input/CLI units, retaining source/alias/binding/cycle suites. Owned fixtures cover six observations/four original charges, re-observation after cancellation/alias changes/restart/closure, exact history/head/replay and conflicts, real empty/maximal pages, shared scopes/current grants, bounded strict input, metadata NoRead and partial-output recovery with native root release. The maximal actual-binary fixture drains bounded output while preserving its child deadline and kill/reap cleanup.

## Anchored interval schedule commands

Use the existing anchored SDK explicitly, without starting a timer or transfer:

```sh
taviolo revise-interval-schedule --config operator.json --principal 1 --library 1 --expected-revision 0 --anchor 1700000000 --interval-seconds 43200 --catch-up all --item-limit 4 < interval-key.json
taviolo inspect-interval-schedule --config operator.json --principal 1 --library 1 --schedule 1 --revision 1
taviolo plan-next-interval-cycle --config operator.json --principal 1 --library 1 --schedule 1 --revision 1 --previous-tick none --observed-at 1700000000
```

Use actual authorized handles and an explicit UTC anchor/cutoff. Revise reads strict piped JSON containing exactly `key`, for example `{"key":"example-interval"}`. The noncredential schedule key uses the existing exact 1..64-byte ASCII letter/digit/dot/underscore/hyphen grammar; case is preserved. The complete document is bounded to 8192 raw bytes with the extra-byte sentinel. Terminal input, duplicate/unknown/missing/wrong fields and invalid keys are refused before configuration/state. Keep keys in the operator-controlled stream, out of arguments/logs; output omits keys and paths. Inspection and planning read no stdin, including terminal input and held pipes. This is a local prerelease operator format, not a stable wire/restore contract.

All canonical scalar/flag checks precede input/configuration access. Principal/library/schedule/revision handles are positive signed-range decimals. Revise expected revision is 0..9223372036854775806; anchor/cutoff are nonnegative signed UTC seconds. Interval seconds and logical-item limit are explicit positive 32-bit values. Catch-up must be explicitly `all` or `latest`, without a deployment default. Exact metadata references require a positive revision. Literal previous tick `none` means no committed occurrence; numeric `0` means the real anchor occurrence and is distinct. Numeric previous ticks extend through signed maximum and are constructed against the same exact schedule revision.

`all` retains missed due occurrences, committing at most one core-selected occurrence/cycle/position per explicit call; later calls use the exact committed predecessor and captured cutoff. `latest` selects the latest due tick and reports the exact skipped-due count. A no-due result reports `found false` without changing progress or creating a cycle; it is not a checkpoint. A later explicit cutoff can be evaluated if that position remains unchanged. Planning never substitutes the wall clock, current head or a different predecessor for caller input. New planning requires the current exact policy head and position through the existing SDK/current grants.

Recover output loss with the identical policy key/expected revision/anchor/seconds/catch-up/item limit or identical planning revision/previous/cutoff. Original committed policy/cycle receipts remain recoverable after later progress, policy edits or cycle admission/closure. A changed body at the original revision or changed cutoff/predecessor for a committed receipt conflicts; do not automatically advance a stale expected value. A new policy revision has its own planning position and requires explicit evaluation. It neither retargets old work nor refills consumed budgets. Unknown policy inspection reports `found false` and creates nothing.

Safe output follows acknowledged exclusive native closure: policy handle/revision/anchor/seconds/catch-up/item limit/current/last tick/replay; planning adds original tick/scheduled UTC/cutoff/previous/skipped count and original cycle with its current limit/admitted/closed metadata. Current progress/cycle observations can change on later reads/replays while the original immutable receipt remains. Every read/retry still checks current scoped grants. These metadata commands need prepared schema23 and create no source key, network request, job, provider continuation, backfill, automatic dispatcher or effective profile grant. Planning creates only an empty durable cycle through the existing SDK. Its source can then be explicitly bound and its observed items/admission charged through the existing commands; old queued/running work does not spend a later cycle's independent item budget, while separate global capacity can still constrain admission/execution.

Run `cargo test -p taviolo --test interval_schedule_commands --locked --offline` and interval input/CLI unit tests, retaining interval SDK and source/alias/binding/page/cycle suites. Owned fixtures cover tick zero versus none, All/Latest, no due, exact old revision/receipt replay, changed cutoff/predecessor/policy conflicts, shared scope/current grants and the due-cycle/source/page/six-seen-four-charged flow. Rejecting output writers reopen native inspection before accepting any bytes, then recover original policy/cycle results after later progress/revision changes.

## Local password administration

After explicit `prepare-state` and provisioning, use the returned local principal ID:

```sh
taviolo set-local-password --config operator.json --principal 1 --login-name local-user --expected-revision 0
taviolo inspect-local-password --config operator.json --principal 1
taviolo revoke-local-password --config operator.json --principal 1 --expected-revision 1
```

`set-local-password` requires one password line from **piped stdin**, supplied through a trusted local source. It refuses terminal input and accepts no password argument or environment/config field. The reader accepts 1-1024 bytes after stripping one optional final LF/CRLF, preserves other bytes/spacing and rejects empty, oversized or multiline input. These are backend bounds, not a complete public account-strength policy.

The login handle uses exact case-sensitive ASCII alphanumeric/`._-` with 1-64 bytes. Bindings stay reserved after revocation and cannot be silently reassigned. Expected revision 0 creates; a reset requires the exact current revision and advances it. Revoke clears the verifier and advances an active revision; repeating at the current disabled revision is a no-op. Explicit re-enable uses a new password set against that disabled revision.

Password commands require the current prepared database schema, never initialize or migrate it, and acknowledge store shutdown before printing fixed revision/enabled/absent metadata. Output excludes the principal, login, path, plaintext and verifier. A lost output can follow commit: inspect current metadata before choosing recovery. Automatically advancing a stale expected revision is a new reset, not an idempotent retry. No previous verifier is retained in logical records; SQLite pages/journals/backups are not securely erased by a change. See [credential lifecycle](../taviolo-runtime/src/credentials/README.md).

## Scope and tests

The CLI combines local administration, one-target outbound HTTP and explicit foreground browser TLS hosting using existing OS permissions. Password verification and guarded HTTP/session mapping use the runtime library. Device access, external credential providers, other typed profile families/presets, unattended orchestration and packaged installation remain future work. Foreground hosting is not complete client, installation or production acceptance.

```sh
cargo clippy -p taviolo --all-targets --locked --offline -- -D warnings
cargo test -p taviolo --locked --offline
```

See [command fixtures](tests/README.md) for process deadlines, platform cases and error/privacy checks.

Database format19 prepares composite discovery-profile storage; no composite command is introduced here. The existing scalar/sparse commands refuse composite selections and fresh lower-kind edits with a fixed compatible-operation error. Exact old schema1/2 reads and identical historical retries remain available after a composite head. Use explicit state preparation before this binary; an older binary needs a consistent pre-upgrade backup rather than a downgrade or ledger rewrite.

Composite desired preferences can now be administered through the native `revise_discovery_profile`/`explain_discovery_profile` SDK and StoreClient. The CLI above continues to expose scalar/sparse operations and explicitly refuses composite selections or fresh edits; a composite command is not available yet. See the [native profile contract](../taviolo-runtime/src/persistence/local_profiles/README.md#composite-discovery-preferences) for exact-history/current-bound semantics. This adds no running service or automatic discovery.

Recurring canonical page/pending/admission integration is available through the trusted native StoreClient and requires explicitly prepared database23. It does not add commands in this CLI. Existing manual page and cycle-admission commands retain their manual-cycle contract and return the explicit interface error for interest-bound cycles; they do not silently append a partial journal. Exact new metadata inspection and page replay do not need the source key, while complete HTTP-intent replay retains established key verification. Provider continuation, trigger policy and owned recurring dispatch remain integration work.

## Recurring-interest desired commands

These trusted local commands save desired recurring intent using the existing
scoped SDK. First register the source and an exact profile revision with the
existing commands. Legacy profile revisions retain their existing discovery
projection; no deployment policy defaults are introduced by these consumers.

```sh
taviolo revise-recurring-interest --config operator.json --principal 1 --library 1 --expected-revision 0 < interest.json
taviolo find-recurring-interest --config operator.json --principal 1 --library 1 < interest-name.json
taviolo inspect-recurring-interest --config operator.json --principal 1 --library 1 --interest 1 --revision 1
```

`interest.json` is one private UTF-8 JSON document, bounded to 8192 raw bytes
including whitespace. Keys remain exact and case-sensitive. The profile key and
positive revision are required references to existing own-library history.

```json
{
  "key": "owned-creator",
  "source": 1,
  "profile": { "key": "normal", "revision": 1 },
  "enabled": true,
  "discovery": {
    "cadence": { "interval_seconds": 60, "catch_up": "all" },
    "recurring_item_limit": 4,
    "initial_backfill": {
      "kind": "most_recent_observed",
      "selection_limit": 8,
      "admission_limit": 3
    },
    "order": "oldest_observed"
  }
}
```

The exact source handle must already belong to the current scope. An existing
interest keeps its original source; an edit does not retarget old work. Each revision
replaces the complete desired interest payload: omitted discovery fields inherit
from profile resolution and do not copy the preceding interest's overrides.
`discovery` may be omitted or empty for an entirely inherited patch. Cadence
uses `all` or `latest`; order uses `oldest_observed` or `newest_observed`.
Backfill is one atomic choice: `disabled`, `all_discovered` with a positive
`admission_limit`, or `most_recent_observed` with positive `selection_limit` and
`admission_limit`. These are durable observation preferences, not a claim of
provider completeness, current permission or a physical quota.

`interest-name.json` contains only `{"key":"owned-creator"}`. Lookup reports the
current desired revision observed now, or `found false` without creating a
record. Inspection consumes no stdin and reports exactly the requested immutable
revision; it does not infer whether that revision is still the head. Unknown,
duplicate, incomplete and invalid fields fail without echoing private input.

Expected revision `0` creates revision 1. Later edits supply the observed head.
An identical target and payload retry returns its original desired revision even
after later edits; changed payloads conflict. All reads and original retries
still require current scoped grants. Disabling intent does not cancel old work,
refund existing charges or rearm previously admitted items.

Output follows acknowledged exclusive store closure and includes safe local
handles, profile revision, desired fields, original recording time and replay
status. Private interest/profile keys are omitted. Keep the exact original
private input for recovery after a failed output or uncertain acknowledgement;
changing keys is not recovery. These commands open no source key, start no
network reader or timer, plan no occurrence and admit no media. They do not
change native persistence format 43 or the configuration schema.

## Composite discovery profile commands

`revise-discovery-profile --config operator.json --library 1 --expected-revision 0` reads one strict private JSON document from piped stdin, bounded to 8192 raw bytes including whitespace. Supply `key`, optional nonzero `parallelism`, an optional exact `parent` (`key` and `revision`), and a sparse `discovery` patch. For example:

```json
{"key":"creator-profile","parallelism":2,"discovery":{"cadence":{"interval_seconds":300,"catch_up":"latest"},"recurring_item_limit":4,"initial_backfill":{"kind":"disabled"},"order":"oldest_observed"}}
```

The patch uses the same native grammar as recurring interests. Omitted/null fields inherit; explicit disabled backfill is distinct. Parent keys and revisions retain their original same-library identity. The existing SDK appends schema3 to the same immutable profile chain; profile payload schema3, bootstrap schema1 and database format43 are separate axes. An identical expected target and complete desired body recover the original snapshot after later edits or lost output. Changed contents conflict. Saving desired preferences does not grant execution permission or clamp them to current conditions.

`explain-discovery-profile --config operator.json --library 1 --revision 1` also reads a bounded private JSON document. It requires `key` and an explicit `context`:

```json
{
  "key":"creator-profile",
  "context":{
    "default_parallelism":1,
    "default_discovery":{
      "cadence":{"interval_seconds":600,"catch_up":"all"},
      "recurring_item_limit":8,
      "initial_backfill":{"kind":"disabled"},
      "order":"oldest_observed"
    },
    "group_discovery":{},
    "subscription_discovery":{},
    "operation_discovery":{},
    "bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}
  }
}
```

Optional `group_parallelism` and `operation_parallelism` are nonzero scalar replacements; optional discovery patches inherit when omitted. The bootstrap's current `max_parallelism` is the authoritative parallelism ceiling and cannot be supplied in the document. Discovery bounds are explicit current caller observations; zero upper ceilings are valid observations (disabled backfill remains representable with zero backfill ceilings). Unsupported effective preferences fail without clamping. Legacy schema1/2 profile revisions project their omitted discovery fields through these explicit defaults. A later parent revision does not rewrite a historical reference.

Both commands require prepared, current, exclusively available trusted local state and acknowledge the existing SDK owner closure before copied output. They print policy observations, numeric revisions, origin kinds and depth without private profile names or paths. An explanation is a current observation, not a persisted job plan, permission, cursor, timer or reservation. It starts no source effects, and later execution still needs fresh bounds and authority.

## Declared source configuration commands

Prepared state, a registered source and its existing scoped download grant are
required. The `feed`, `opds2` and `opds12` families each expose
`revise-<family>-source-configuration`,
`inspect-<family>-source-configuration` and
`inspect-<family>-source-configuration-head`. For example:

```sh
taviolo revise-feed-source-configuration --config operator.json --principal 1 --library 1 --source 1 --expected-revision 0 < desired-feed.json
taviolo inspect-feed-source-configuration --config operator.json --principal 1 --library 1 --source 1 --revision 1
taviolo inspect-feed-source-configuration-head --config operator.json --principal 1 --library 1 --source 1
```

Revision input is one strict piped JSON document, limited to 8 KiB including
whitespace. It has `document` and `limits` fields. All limits are explicit:

| Family | Required `limits` fields |
| --- | --- |
| `feed` | `bytes`, `entries`, `depth`, `text`, `representations` |
| `opds2` | `bytes`, `publications`, `depth`, `text`, `links`, `nodes` |
| `opds12` | `bytes`, `entries`, `depth`, `text`, `links`, `events`, `attributes`, `namespaces` |

The existing parser constructors enforce their positive bounded ranges. For an
owned feed, an example desired document is:

```json
{"document":"https://owned.example.test/feed.xml","limits":{"bytes":65536,"entries":64,"depth":16,"text":4096,"representations":4}}
```

Metadata commands consume no stdin and return numeric revision/current-head,
recorded-time and parser-limit observations, without exposing the document
address. A missing current head reports `found false`; a missing exact revision
is an error. Output follows acknowledged native closure. Retrying the original
predecessor and complete desired body recovers its original revision even after
later edits; `current` can then be false and `replayed` true. Different input at
the same original target conflicts. These commands save declared inputs without
fetching a document, scheduling a run or admitting media.

### Original configured-source run inspection

`inspect-feed-source-run`, `inspect-opds2-source-run` and
`inspect-opds12-source-run` accept `--config`, `--principal`, `--library` and
`--run`. Append `-observation` to the command to inspect the original complete
bounded document receipt instead of the current native lifecycle metadata.
These six commands read no stdin, so an open pipe cannot hold up inspection.

Output identifies the original run, mode, source configuration revision,
anchored schedule/tick, cycle and interest revision. Attempts, due time and
reconciliation state describe the current native lifecycle; an elapsed lease or
process exit is not reported as a stopped effect. An observation additionally
reports its original generation, byte length, HTTP status, redirect count and
recorded time. A missing run or absent complete observation reports `found false`.
Document addresses, provider bodies, local names and keys are omitted. Inspection
requires current scoped grants and acknowledges store closure before output.
It makes no claim, source request, policy adoption or media admission; a complete
bounded document receipt does not establish provider exhaustion or media success.

## Explicit recurring source planning

For each `feed`, `opds2` and `opds12` family, use:

- `bind-<family>-source-schedule --config <path> --principal <id> --library <id> --interest <id> --schedule <id>`
- `inspect-<family>-source-schedule --config <path> --principal <id> --library <id> --interest <id>`
- `plan-next-<family>-source-run --config <path> --principal <id> --library <id> --mode <observe-or-pending-drain>`

Binding and association inspection read no stdin. Planning requires piped JSON
with one complete original recipe, bounded to 8192 raw bytes including whitespace.
For a synthetic schedule anchored at UTC second 100, an example recipe is:

```json
{
  "schedule": {"id": 1, "revision": 1},
  "previous": {"kind": "first"},
  "observed_at": 100,
  "interest_revision": 1,
  "configuration": {"source": 1, "revision": 1},
  "alias": {"kind": "none"},
  "max_attempts": 2,
  "context": {
    "default_parallelism": 2,
    "default_discovery": {
      "cadence": {"interval_seconds": 60, "catch_up": "all"},
      "recurring_item_limit": 4,
      "initial_backfill": {"kind": "disabled"},
      "order": "oldest_observed"
    },
    "bounds": {
      "minimum_interval_seconds": 30,
      "max_recurring_items": 16,
      "max_backfill_admissions": 4,
      "max_recent_selection": 64
    }
  }
}
```

Use `previous: {"kind":"after","tick":0}` for an exact predecessor in the
selected schedule revision, and `alias: {"kind":"exact","id":1,"revision":1}`
for original alias provenance. The first/after and none/exact choices are required.
Group/operation parallelism and discovery patches retain their existing optional
inheritance grammar; the interest supplies its stored subscription preferences.
The bootstrap configuration supplies the operator ceiling, which JSON cannot
replace. Native input does not clamp preferences or adopt current defaults;
the existing SDK validates the resulting policy and current scoped grants.

Binding is exact and idempotent. Planning commits at most one anchored occurrence;
`due false` advances no position. Retry uncertain output with the same scope,
mode, complete JSON and bootstrap-derived context. Changing the bootstrap ceiling
changes that context. Later desired configuration/alias heads do not reinterpret
an original occurrence, and changing its mode is refused. New plans still require
compatible current enabled intent, configuration and policy. Output includes
original numeric references, effective policy ceilings and current native state;
addresses, keys and local names are omitted. Success follows acknowledged store
closure. These commands start no request, claim, worker, timer or media admission;
a plan establishes no provider exhaustion, completion or physical-stop proof.

## State-free browser contract export

```sh
taviolo export-browser-schema-v1 --composition session > v1-browser-session.json
taviolo export-browser-schema-v1 --composition http-queue > v1-browser-http-queue.json
```

These explicit compositions export the API crate's reviewed draft OpenAPI service
contract through the existing native SDK, as deterministic pretty-printed JSON
and one newline. They require no bootstrap configuration or stdin, open no state
or listener, and grant no authority. Output is written and flushed; an output
failure returns the existing nonzero diagnostic. Discard partial output after
failure and repeat the export. Missing/unknown composition or extra arguments
return usage status 2 with no document.

The composition describes the intended host configuration, not the capabilities
or permissions of a running installation. See the [API contract](../taviolo-api/README.md)
for semantic bounds and the [reviewed snapshots](../../contracts/openapi/README.md).
Wire major 1 remains draft; this command does not declare a complete stable API,
serve a host, provision accounts or qualify a product client.

## Explicit browser job cancellation

To opt into observation plus cancellation, select
`{"kind":"http_queue_control","operator_permits":true}` (or explicit `false`)
in the existing private host recipe. Existing `session` and `http_queue`
recipes retain their behavior. Current normal sessions, scoped download grants
and the operator decision remain required. See the
[browser mapping](../taviolo-runtime/src/http/README.md#explicit-queue-control)
for the empty-body cancellation request and precise response. Acknowledgment
records durable cancellation intent, not physical worker stop or freed capacity.
Export this draft contract without a host or configuration:

```sh
taviolo export-browser-schema-v1 --composition http-queue-control
```

## Explicit browser job admission

In the existing private foreground browser recipe, select this composition to
enable bounded durable HTTP intent admission, observation and cancellation:

```json
{"kind":"http_queue_admission","operator_permits":true,"max_pending":16,"max_bytes":1048576,"max_attempts":3}
```

All other recipe fields and hosting requirements remain mandatory. These numeric
budgets are trusted local host configuration, separate from the HTTP request's
decimal-string byte budget. Selecting the composition creates no account, grant
or worker. The normal session-aware SDK enforces current authority and preserves
exact complete-input retries, including replay at capacity. The
[HTTP mapping](../taviolo-runtime/src/http/README.md#explicit-job-admission)
describes receipts and precise fixed error categories. Export its draft contract
without opening configuration, state or a listener:

```sh
taviolo export-browser-schema-v1 --composition http-queue-admission
```
