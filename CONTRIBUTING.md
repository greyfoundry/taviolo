# Contributing

Taviolo contains initial pure Rust rules, draft wire/schema components, a local state-directory ownership guard, an application ownership skeleton, repeatable repository tooling and an independent documentation application. There is no runnable content application or self-hosting package yet.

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

Draft schema regeneration and snapshot checks are documented in `contracts/openapi/README.md`. No endpoints or stable API contract exist.

## Documentation

See [the docs package](docs/README.md) for its independent installation, build, authoring and browser tests. Root checks lint authored Markdown/MDX; the docs suite checks rendered website routes, anchors, metadata and interaction rather than guessing framework URLs from source filenames.

## Dependency updates

Renovate is the version-update bot; Dependabot supplies vulnerability alerts and security-fix PRs. Maintainers must enable the Renovate App for this repository. Do not configure competing version-update bots.

Actions and tooling are pinned, major updates remain separate, and updates are not automatically merged. Licence-policy checks will follow an explicit project licence decision.

## Boundaries

Keep domain policy independent of runtime/UI frameworks. External adapters implement capabilities; they do not bypass authority, retention or durable execution semantics.

Never commit credentials, personal content, private service responses or machine-specific state.

## Licensing

An original-code licence has not been selected yet. Contribution and distribution terms must be established before accepting external code contributions.
