# Taviolo entry points

Thin composition for explicit offline operator administration. It depends on the runtime APIs, not SQLx, a second domain model or a scheduler.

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

Choose a case-sensitive key of 1-64 ASCII letters, digits, `.`, `_` or `-`; repeat the **same key** to recover the same pair after an uncertain result. Repetition never restores a revoked grant. A different key creates another scope. IDs are database-local handles, not credentials, authenticated accounts or global/wire identifiers. Database schema 5 is separate from JSON configuration schema 1.

Commit can precede an output or close failure. After any required restart, retry the same root/key; do not change keys, delete receipts, reset identity allocation or remove state files as recovery. The runtime's exact permission-check/revoke operations are trusted-local library APIs, not additional CLI commands or remote authorization endpoints. See [authority semantics and limits](../taviolo-runtime/src/persistence/README.md#trusted-local-authority).

`revise-local-profile` appends one immutable desired parallelism revision in the selected existing library and case-sensitive profile key. Use the library ID returned by provisioning; `1` above is illustrative. Expected revision `0` addresses revision1 of an absent chain. Subsequent edits supply the observed head. An identical target/payload retry returns its original revision even after later edits; different contents or stale/gapped edits conflict. Storage can accept a preference above the current ceiling because it is not execution permission.

`explain-local-profile` reads exactly the supplied revision and validates the stored value or explicit `--parallelism` replacement against the current configuration ceiling. It never selects an implicit latest revision, clamps a value or rewrites history. Both commands require an existing fully prepared database5; they do not initialize or migrate state. Profile keys have the same ASCII alphabet/length bounds as provisioning keys, but identify independent library-scoped revision chains.

Numeric arguments use canonical ASCII decimal with no signs, whitespace or leading zeros; only an expected revision can be `0`. Libraries and stored revisions are positive signed 64-bit local values; expected revisions must leave room for a successor; parallelism is1..65535. Invalid syntax returns2; well-shaped out-of-range values return1. Success prints only revision/value/source/current-ceiling observations after closure, never the profile key or paths. After output/commit uncertainty and any required restart, retry the **same library/key/expected revision and desired value**, rather than creating a new edit. See [profile recovery and trust](../taviolo-runtime/src/persistence/README.md#immutable-local-profile-revisions).

Exit status 0 means success/help, 2 means invalid command syntax, and 1 means a loading/validation/preparation/output failure. Syntax, input and preparation errors produce no success output; messages omit supplied paths/values and raw error sources. Help never loads configuration. An output-write failure is reported without a panic or raw I/O detail.

Unconfirmed connection establishment/closure can retain authority until the command exits. Never delete the lock, database or sidecars to bypass ownership. The command has no automatic alternate source/root or in-memory fallback.

## Local password administration

After explicit `prepare-state` and provisioning, use the returned local principal ID:

```sh
taviolo set-local-password --config operator.json --principal 1 --login-name local-user --expected-revision 0
taviolo inspect-local-password --config operator.json --principal 1
taviolo revoke-local-password --config operator.json --principal 1 --expected-revision 1
```

`set-local-password` requires one password line from **piped stdin**, supplied through a trusted local source. It refuses terminal input and accepts no password argument or environment/config field. The reader accepts 1-1024 bytes after stripping one optional final LF/CRLF, preserves other bytes/spacing and rejects empty, oversized or multiline input. These are backend bounds, not a complete public account-strength policy.

The login handle uses exact case-sensitive ASCII alphanumeric/`._-` with 1-64 bytes. Bindings stay reserved after revocation and cannot be silently reassigned. Expected revision 0 creates; a reset requires the exact current revision and advances it. Revoke clears the verifier and advances an active revision; repeating at the current disabled revision is a no-op. Explicit re-enable uses a new password set against that disabled revision.

Commands require current prepared database5, never initialize/migrate it, and acknowledge store shutdown before printing fixed revision/enabled/absent metadata. Output excludes the principal, login, path, plaintext and verifier. A lost output can follow commit: inspect current metadata before choosing recovery. Automatically advancing a stale expected revision is a new reset, not an idempotent retry. No previous verifier is retained in logical records; SQLite pages/journals/backups are not securely erased by a change. See [credential lifecycle](../taviolo-runtime/src/credentials/README.md).

## Scope and tests

This is local offline administration using existing OS permissions. Password verification exists in the runtime library; network login/session/device/API access, `serve`, a content application/kernel, external credential providers, profile inheritance/presets/execution admission and packaged installation remain future work.

```sh
cargo clippy -p taviolo --all-targets --locked --offline -- -D warnings
cargo test -p taviolo --locked --offline
```

See [command fixtures](tests/README.md) for process deadlines, platform cases and error/privacy checks.
