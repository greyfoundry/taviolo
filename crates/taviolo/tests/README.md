# Entry-point tests

`browser_host_commands.rs` runs the foreground executable with a private recipe,
generated TLS identity, disposable prepared state and an owned verified TLS
client. It observes actual readiness and the three existing route compositions and explicit queue control, verifies
exclusive ownership while serving, then requires successful interrupt shutdown
and state reopening. Unix fixtures deliver SIGINT and SIGTERM to their own held
child PID. The native Windows parent invokes its explicitly ignored helper in
a separate owned console; that helper delivers CTRL-BREAK to the positive CLI
process-group ID only, never group zero or the CI runner's console. Helper
success and its marker are mandatory, with bounded waits and owned-tree cleanup
on failure. Readiness and ordinary child shutdown retain 20-second deadlines.
Malformed recipes and missing identity files give fixed diagnostics without
opening native state. Binary units also require grammar/terminal refusal before
input/configuration and acknowledged state closure after readiness write or
flush failure. These fixtures do not certify a browser client or production host.

`offline_commands.rs` invokes the actual built binary over parent-owned temporary configuration/state. Eleven portable cases verify help/grammar/exits, noncreating validation, real repeated preparation, owned-root contention, fail-before-database validation, byte bounds, safe output and native Unicode source paths.

Additional Unix cases use a non-UTF8 filename and an explicit source symlink. The Linux FIFO fixture uses the system `mkfifo` utility and requires refusal without waiting for a writer. It is an ordinary failing-on-error case, not a setup-dependent successful skip.

`local_authority_commands.rs` adds nine portable actual-binary cases for help/grammar, keyed identity reuse, distinct scopes, owned/missing roots, fail-before-state validation, native/relative config paths, safe errors and retained ownership through failed open/process exit. Each OS also rejects a native non-text key without lossy conversion: non-UTF8 on Unix, unpaired UTF-16 on Windows.

`local_profile_commands.rs` adds ten portable actual-binary cases for immutable retry after later edits/restart, library/key-case selection, conflicts/exact missing selections, current configuration ceilings and explicit replacement, grammar/ranges/keys before effects, owned/missing/unprepared roots, native relative Unicode config and real failed-open retained ownership through process exit. An additional case on each OS rejects native non-text profile keys and numeric arguments without lossy conversion.

`local_password_commands.rs` adds eight actual-binary cases for setup/inspect/revoke/checked re-enable across restarts, missing-state refusal, bounded piped password lines, grammar/scalars/login validation before effects, ownership, native Unicode config paths and non-text argument rejection. The command accepts no password argument, and diagnostics/metadata never echo a plaintext, login, verifier or path. Five binary units include rejected password output followed by safe inspection/conflict and terminal-input refusal without reading a secret.

Existing children have a 20-second parent deadline with kill/reap cleanup; password-command children allow 30 seconds and receive bounded piped synthetic input. All emit bounded output. Lost provisioning output recovers the same IDs; lost profile output recovers the original revision even after a later edit. Lost password output can follow commit and requires inspecting current metadata instead of automatically advancing the checked revision.

```sh
cargo test -p taviolo --locked --offline
```

The native content fixtures additionally exercise controlled local HTTP, explicit retry policy without automatic networking, current grant rejection, future schedules, terminal retirement, and real killed sealed/published children recovered through the CLI. Corrupt prepared bytes remain preserved while a bounded cursor reaches a later valid job; lost recovery output leaves a verified asset inspectable without duplication. The ignored recovery child is explicitly invoked by its owned parent, which waits for complete readiness and kills/reaps it.

Retained-partial commands inspect bounded history and select the later of two retired stages while preserving the earlier bytes and a completed offline asset. Fixtures cover pending charges after readonly refusal, exact replay after lost output, preservation of a reappeared confirmed name, foreign selectors/cursors and cleanup without download grants or source keys. Binary units reject malformed selectors, bounds and grammar before configuration or stdin access. Runtime fixtures separately verify active/prepared/completed refusal and the actual indexed queries.

The existing runtime OS matrix also runs this complete package on Linux/Windows. These are local operator composition and controlled outbound HTTP checks, not network-session authentication, host-isolation, installation, physical disk-exhaustion or power-loss support certification.

The copied-CLI case copies the actual built executable into a fresh temporary directory and supplies only explicit temporary configuration/state, a fresh working directory and a minimal process environment (the Windows system directory is retained on Windows). That copy prepares and provisions state, receives an explicit download grant, captures owned loopback bytes, then replays the completed request and verifies/reads those bytes after source shutdown and process/store closure. It inherits no helper search path, home or workspace arguments. This is executable composition evidence on the current host, not filesystem isolation, an installer, a release-profile assertion or clean-machine qualification.

`discovery_cycle_commands.rs` exercises actual binary cycle open/inspect/close/replay with stdin held open, and six-item/four-admission piped-input workflows across process restarts and closure. It checks source/key privacy, fixed missing/revoked errors and immutable receipts. CLI units verify grammar/ranges before configuration/source IO and recover committed cycle/item results after output rejection; the rejecting writer checks native root release before output. Runtime SDK/native tests retain the business-rule coverage.

`discovery_cycle_source_commands.rs` exercises the actual offline binding/inspection consumers with held-open stdin. Owned source/alias/cycle fixtures retain exact historical selection after reassignment/unbinding, refuse changed/retroactive attribution, preserve original charges and interval occurrences, and recheck current scoped grants on reads/replays. CLI units cover scalar/complete-option grammar before config and recovery after partial output with acknowledged native root release. These commands start no source effects.

`discovery_page_commands.rs` exercises actual bounded page record/history/head consumers. It keeps six seen observations distinct from four original charges through cancellation, source alias changes, closure and restart; exact historical selectors/replay, changed tuples, empty/exhausted versus unknown pages, shared scope/current grants and held metadata stdin remain explicit. The legal 256-item case concurrently drains bounded stdout/stderr under the same 20-second deadline and kill/reap cleanup so normal multi-line output cannot fill a small platform pipe. Native reader/CLI units cover raw/item/shape bounds, private diagnostics, pre-configuration parsing, NoRead selectors and partial-output recovery after later heads with acknowledged root release.

`interval_schedule_commands.rs` exercises actual policy edit/history/planning consumers with metadata stdin held open. Tick 0 versus None, All/Latest, exact cutoff/predecessor/revision conflicts, old receipts after later edits, scoped current grants and distinct case-sensitive keys remain explicit. The due-cycle/source-binding/page/admission workflow keeps six observations/four original charges separate from later independent cycle budgets after cancellation/closure. Reader/CLI units enforce strict private key bounds and scalar/terminal/NoRead behavior before configuration; output-failure writers reopen native inspection before writing any bytes and then recover original committed policy/cycles.

`recurring_interest_commands.rs` exercises desired recurring-interest revisions through the actual binary: original retry after a later edit, exact cold historical inspection, current lookup, immutable source binding, current scoped grants and foreign-library refusal. Metadata stdin remains held open under the existing 20-second child deadline. Four native input units retain bounded strict documents and the full sparse discovery patch; two CLI units cover pre-configuration grammar/input boundaries and output rejection after acknowledged closure. These commands save or inspect desired intent without planning occurrences or admitting media.

`discovery_profile_commands.rs` exercises immutable schema3 retry after later child/parent edits, cold exact explanations, legacy schema1/2 projection through explicit defaults, current bounds and the bootstrap ceiling. The existing 20-second child deadline includes concurrent bounded stdout/stderr drains on both OSes. Four native reader units retain strict documents/context/bounds and private diagnostics; two CLI units retain pre-input grammar/terminal refusal and lost-output recovery after acknowledged native close.

`source_configuration_commands.rs` exercises all three declared source families
through the actual CLI. It checks original revision/body retries after later
heads, exact parser-limit history, input-free cold metadata, current scope and
grant decisions, and absence of HTTP job admission. Its owned subprocesses drain
bounded stdout/stderr concurrently and retain the 20-second child deadline.

## Configured-source run CLI contracts

`source_run_commands.rs` exercises cold original feed, OPDS2 and OPDS1.2 run
and observation inspection through the actual CLI with stdin held open. Owned
loopback producers create one bounded receipt through the existing SDK and are
positively joined; repeated cold inspection makes no HTTP request or attempt.
The cases retain the original configuration after later edits and enforce
current grants and native scope. CLI units cover exact grammar before config
loading, every native lifecycle state including reconciliation uncertainty,
and acknowledged owner closure even when output rejects a missing result.

## Explicit source planning contracts

`source_plan_commands.rs` covers both observe and pending-drain for feed, OPDS2
and OPDS1.2 through the actual CLI. Owned synthetic fixtures verify exact binding,
no-due/no-progress, original occurrence recovery after configuration/alias edits
and later plans, mode conflicts, current grants and scope, and zero media jobs,
attempts or completed observations. Scalar binding/inspection leave stdin open.
The shared test-only fixture lives in `support/source_plan_fixture.rs`.
CLI units prove closure before rejected binding/plan output and exact retry in
both modes. Native readers cover full references/context, bootstrap ceilings,
explicit first/after and none/exact choices, strict private diagnostics and the
8192-raw-byte bound. No test creates a source HTTP owner or contacts a provider.

## Standalone browser contract export

`browser_schema_commands.rs` runs the real executable against both reviewed
service snapshots, repeatability, explicit composition, strict usage and help.
An owned invalid `operator.json` sentinel stays byte-identical and no state files
appear. Stdin remains open throughout success, so an accidental read fails the
20-second fixture deadline. Concurrent bounded readers drain stdout (128 KiB)
and stderr (16 KiB), avoiding a pipe-buffer deadlock for the larger schema.
Every child is waited for, or killed and reaped on timeout. Separate CLI unit
cases require write and flush failures to return the fixed output category.
These are contract-tool checks, not listener, browser or complete-client gates.

The foreground control case logs in over generated verified TLS, cancels an
owned ready job twice and reads the same cancelled state without attempts.
Each TLS call retains its five-second deadline. The native Windows console
wrapper has 400 seconds for four compositions and these additional calls;
individual readiness, sender and child-stop assertions stay at 20 seconds.
`browser_schema_commands.rs` additionally exports the separate control document
without opening native state or reading stdin.
