# Runtime integration tests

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

The same controller now hosts production preparation. An additional real-policy-error case verifies awaited SQLx closure and reacquisition; fake acknowledgements remain explicitly separate from those native operations.

## Public preparation and migrations

```sh
cargo test -p taviolo-runtime --test database_bootstrap --locked --offline
```

Sixteen ordinary bootstrap cases cover the report and real identity/ledger, idempotence/root aliases, preserved fixture rows, independent-process exclusion, refusal of foreign/malformed/dirty/future history, empty-ledger recovery, fixed error display, real failed-open retention and classified SQLite busy under a competing writer. A lookalike ledger with additional constraints must be refused before WAL admission. Reopened files are inspected under separately acquired authority.

The ignored `bootstrap_child` is IPC plumbing explicitly executed by the ordinary parents. The writer fixture deliberately bypasses authority to inject SQLite contention; a separate contender must return a classified busy source within the parent process deadline, confirm closure and reacquire authority before reporting. No sleep-based timing or millisecond performance SLO is asserted.

Adjacent migration unit tests use the same private preparation path with test-owned histories: invalid manifests, changed embedded checksums, missing applied prefixes and failed second migration rollback/reopen followed by corrected recovery. These do not add a public arbitrary-SQL interface, domain schema, backup/restore or power-loss proof.

## Process fixtures

`state_lock_holder_child` is an ignored IPC entry point, explicitly invoked by the parent tests. Parents wait for flushed acquisition acknowledgement, then request release or kill and reap the child. Deadlines and cleanup guards bound failure paths; assertions do not depend on sleep timing.

The owner-lifecycle and bootstrap tests likewise invoke their ignored child entries explicitly. Do not run every ignored case indiscriminately: children require parent-owned fixtures and IPC setup.

## Mandatory Windows file-link gate

The default suite separately ignores `windows_file_symlink_is_rejected` because creating its file link requires Windows privileges. CI must run it explicitly on Windows:

```sh
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected --list
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected
```

Discovery must find exactly one case and execution must report one passing test. A zero-match filter is not verification. Setup failure, including OS error 1314, fails the gate; no capability-based successful skip is used. Default-suite success alone does not verify this fixture.

CI runs focused runtime checks on Linux and Windows. These are development checks, not a supported-filesystem or platform-support matrix.

Future live-store, authentication/persisted configuration, HTTP, fake-adapter and external-boundary fixtures belong here. Cross-module lifecycle/recovery scenarios belong under the repository's `tests/scenarios/` boundary.
