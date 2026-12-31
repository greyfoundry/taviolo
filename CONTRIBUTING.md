# Contributing

Taviolo contains initial pure Rust rules, draft wire/schema components, local state ownership, bounded SQLite preparation, trusted-local authority records and explicit offline commands, repeatable repository tooling and an independent documentation application. There is no content service or self-hosting package yet.

## Repository checks

Use the Node.js version in `.node-version` and the pnpm version in `package.json`:

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm check
```

The checks include Markdown/JavaScript lint, repository-tooling tests, local documentation links, tracked-file hygiene and workflow policy. CI also runs zizmor, dependency review and CodeQL. Repository checks are not application or platform-compatibility tests.

Build commands, repeatable application tests, fixtures and CI checks must accompany their implementation and remain available in the repository. Do not claim compatibility or test success from directory placeholders.

## Rust library checks

Install Rust with rustup; `rust-toolchain.toml` pins the stable toolchain, Clippy and rustfmt. From the repository root:

```sh
rustup toolchain install --no-self-update
cargo fetch --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --all-targets --locked --offline
cargo test --workspace --doc --locked --offline
cargo tree -p taviolo-core --locked --offline
```

The core has no third-party dependencies; the independent API crate uses pinned Serde/Utoipa dependencies. Cargo checks run offline after the toolchain and locked workspace graph have been fetched. CI rejects a nonempty core dependency tree. Grant matching assumes trusted identities; neither it nor numeric profile validation establishes a production authentication or runtime boundary.

The runtime guard coordinates cooperating processes in a trusted, stable local directory; it is not access control or SQLite durability. Its Unix-only libc dependency supplies file-open constants; tempfile and wait-timeout are test-only. Linux/Windows CI runs the runtime suite, including a separate mandatory Windows file-symlink rejection gate. See [runtime fixtures](crates/taviolo-runtime/tests/README.md) for exact commands, ignored IPC-helper handling and the privileged fixture limitation. Passing the default suite does not verify the Windows file-link case or establish platform support.

The runtime also uses pinned SQLx/Tokio for synchronous database preparation on a private owner thread. Native and public bootstrap tests cover SQLite identity/options, read-only compatibility checks, immutable transactional history, real close/reopen, failed-open retention and busy handling. Bundled `libsqlite3-sys` 0.40.0 is the latest compatible native line for SQLx 0.9.1; 0.41.0 is outside its range. Keep migration SQL LF-only for platform-independent checksums; the repository Git fixture checks Windows-style checkout conversion.

Preparation returns no live connection/pool. An unconfirmed connect/close or unwind can retain authority until process exit: restart the process rather than deleting the lock/database/sidecars. This is not a live execution kernel, backup/restore or power-loss certification. See [persistence policy](crates/taviolo-runtime/src/persistence/README.md).

The runtime configuration suites validate strict JSON settings and bounded reader/regular-file loading without state effects. Run `cargo test -p taviolo-runtime --test bootstrap_configuration --locked --offline` and `cargo test -p taviolo-runtime --test bootstrap_loading --locked --offline`. See [configuration usage](crates/taviolo-runtime/src/configuration/README.md) for trust/read limits and value-free diagnostics.

`cargo test -p taviolo-runtime --test local_authority --locked --offline` exercises atomic keyed scope provisioning, current exact checks, revoke, real rollback/uncertain commit, migration boundaries and bounded process recovery. Runtime uses core's grant rule; no connection/pool or raw SQL escapes. Database version 3 does not change bootstrap JSON version 1. See [authority semantics](crates/taviolo-runtime/src/persistence/README.md#trusted-local-authority).

`cargo test -p taviolo-runtime --test local_profiles --locked --offline` exercises immutable library-scoped parallelism revisions, retry of an exact target after later edits, conflicts, current-ceiling explanation/explicit replacement, actual rollback/uncertain commit and migration3 history constraints. The actual-binary `local_profile_commands` suite covers offline revision/explanation, safe canonical arguments, current configuration ceilings and process recovery. These synchronous APIs require current prepared state; inheritance and execution admission remain future work. See [profile semantics](crates/taviolo-runtime/src/persistence/README.md#immutable-local-profile-revisions).

The thin [offline binary](crates/taviolo/README.md) implements help, `check-config`, `prepare-state`, `provision-local-scope`, `revise-local-profile` and `explain-local-profile` with explicit arguments. `cargo test -p taviolo --locked --offline` runs bounded child-process fixtures and output-error/retry units. CI explicitly validates the complete package on Linux/Windows as well as the full workspace. This is not a server, authentication, environment merge or scheduler.

Draft schema regeneration and snapshot checks are documented in `contracts/openapi/README.md`. Native browser discovery/session and opt-in queue/single-job resources have implemented mappings and reviewed service descriptions, with owned runtime contract tests. A complete stable public API and SDK compatibility guarantee remains unfinished.

## Documentation

See [the docs package](docs/README.md) for its independent installation, build, authoring and browser tests. Root checks lint authored Markdown/MDX; the docs suite checks rendered website routes, anchors, metadata and interaction rather than guessing framework URLs from source filenames.

## Dependency updates

Renovate is the version-update bot; Dependabot supplies vulnerability alerts and security-fix PRs. Maintainers must enable the Renovate App for this repository. Do not configure competing version-update bots.

Actions and tooling are pinned, major updates remain separate, and updates are not automatically merged. Review licence compatibility and preserve third-party notices when adding or updating dependencies.

## Boundaries

Keep domain policy independent of runtime/UI frameworks. External adapters implement capabilities; they do not bypass authority, retention or durable execution semantics.

Never commit credentials, personal content, private service responses or machine-specific state.

## Licensing

Original code and documentation use the [Apache License 2.0](LICENSE). Contributions intentionally submitted for inclusion are covered by its section 5 unless explicitly stated otherwise; identify any differently licensed third-party material before submitting it. Contribute only material you have the right to license. Contributors retain their copyrights; no copyright assignment is required here.

Redistributed copies and derivatives must follow Apache's section 4, including providing the licence, identifying changed files and preserving applicable notices. Keep the Greyfoundry attribution and original repository link from [NOTICE](NOTICE) for covered Taviolo material, including in renamed or independently maintained forks. These are the standard licence requirements, not an additional UI-branding or clean-room-reimplementation restriction.

Dependencies and third-party assets retain their own licences. The static documentation bundles matching copies of the project licence and attribution notice; repository tests check that those copies remain consistent.
