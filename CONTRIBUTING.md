# Contributing

Taviolo contains initial pure Rust rules, an application ownership skeleton, repeatable repository tooling and an independent documentation application. There is no runnable content application or self-hosting package yet.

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
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --all-targets --locked --offline
cargo test --workspace --doc --locked --offline
cargo tree -p taviolo-core --locked --offline
```

The initial core has no third-party dependencies, so these Cargo commands work offline after the toolchain is installed. CI rejects a nonempty core dependency tree. Grant matching assumes trusted identities; neither it nor numeric profile validation establishes a production authentication or runtime boundary.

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
