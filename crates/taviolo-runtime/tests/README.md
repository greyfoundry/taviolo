# Runtime integration tests

`state_authority.rs` tests independent-handle and cross-process exclusion, graceful release, kill-and-reap release, canonical aliases, distinct directories, lock-file byte preservation, invalid paths and displayed-error privacy. Platform fixtures cover Unix file links/new-file mode and Windows junctions/delete sharing.

From the repository root, after fetching the pinned toolchain and locked graph:

```sh
cargo test -p taviolo-runtime --locked --offline
```

This also runs error-mapping unit tests and compile-fail examples for Clone and borrowed-root lifetimes. Constructed permission/unsupported errors test mapping, not actual denied-ACL or unsupported-filesystem behaviour.

## SQLite native contract

`sqlite_contract.rs` tests the actual bundled SQLite version/source identity, explicit connection settings across reopen, FTS5, disabled SQL extension loading and transactional SQLx migration/history behaviour:

```sh
cargo test -p taviolo-runtime --test sqlite_contract --locked --offline
```

Both cases are ordinary nonignored tests over disposable local databases. SQLx and Tokio are currently test-only dependencies. These native contracts do not implement or verify a production database owner, preparation API, migration history, cancellation-safe shutdown or power-loss durability.

## Owner lifecycle controller

The adjacent `persistence::sqlite` unit tests exercise a private owner-thread controller with injected open/close acknowledgements:

```sh
cargo test -p taviolo-runtime --lib persistence::sqlite::tests --locked --offline
```

Ten nonignored cases cover acquisition-before-open, an abandoned result receiver, confirmed release and fail-closed retention after open/close failure or unwind. Every attempted connection needs its own close acknowledgement; unconfirmed success is also rejected. Retained-lock cases run only in isolated children: parents observe the typed failure and contention while the child stays alive, then kill/reap it and reacquire.

The controller currently compiles only in tests. This is not real SQLx shutdown, a production preparation API or cancellation-safe database integration.

## Process fixtures

`state_lock_holder_child` is an ignored IPC entry point, explicitly invoked by the parent tests. Parents wait for flushed acquisition acknowledgement, then request release or kill and reap the child. Deadlines and cleanup guards bound failure paths; assertions do not depend on sleep timing.

The owner-lifecycle unit tests likewise invoke their ignored `owner_lifecycle_child` IPC entry explicitly. Do not run every ignored case indiscriminately: both children require parent-owned fixtures and IPC setup.

## Mandatory Windows file-link gate

The default suite separately ignores `windows_file_symlink_is_rejected` because creating its file link requires Windows privileges. CI must run it explicitly on Windows:

```sh
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected --list
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected
```

Discovery must find exactly one case and execution must report one passing test. A zero-match filter is not verification. Setup failure, including OS error 1314, fails the gate; no capability-based successful skip is used. Default-suite success alone does not verify this fixture.

CI runs focused runtime checks on Linux and Windows. These are development checks, not a supported-filesystem or platform-support matrix.

Future production database, auth/configuration, HTTP, fake-adapter and external-boundary fixtures belong here. Cross-module lifecycle/recovery scenarios belong under the repository's `tests/scenarios/` boundary.
