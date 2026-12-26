# Taviolo entry points

Thin composition for explicit offline operator administration. It depends on the runtime APIs, not SQLx, a second domain model or a scheduler.

## Commands

From the repository root, after fetching the pinned toolchain and locked graph:

```sh
cargo run -p taviolo --locked --offline -- --help
cargo run -p taviolo --locked --offline -- check-config --config operator.json
cargo run -p taviolo --locked --offline -- prepare-state --config operator.json
```

Create the explicit UTF-8 JSON file using the [bootstrap format](../taviolo-runtime/src/configuration/README.md). No file is discovered automatically and no environment/default configuration is merged. Source paths use native OS strings; relative source paths use the current directory, independently of the required absolute state root.

`check-config` only loads/validates the bounded regular file. It does not create a state directory, acquire `instance.lock`, open SQLite or enforce the configured ceiling.

`prepare-state` validates the entire configuration first, then calls the existing synchronous [preparation API](../taviolo-runtime/src/persistence/README.md). The selected trusted, stable local root must already exist. This can create/audit/migrate the initial state database and returns copied schema/SQLite observations only after acknowledged connection closure. It does not start a service or expose a live pool.

Exit status 0 means success/help, 2 means invalid command syntax, and 1 means a loading/validation/preparation/output failure. Syntax, input and preparation errors produce no success output; messages omit supplied paths/values and raw error sources. Help never loads configuration. An output-write failure is reported without a panic or raw I/O detail.

Unconfirmed connection establishment/closure can retain authority until the command exits. Never delete the lock, database or sidecars to bypass ownership. The command has no automatic alternate source/root or in-memory fallback.

## Scope and tests

This is local offline administration using existing OS permissions, not a remote authentication boundary. No `serve`, content application, kernel, persisted authority/profile subsystem, packaged installer or supported-platform claim exists.

```sh
cargo clippy -p taviolo --all-targets --locked --offline -- -D warnings
cargo test -p taviolo --locked --offline
```

See [command fixtures](tests/README.md) for process deadlines, platform cases and error/privacy checks.
