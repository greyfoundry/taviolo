---
title: Contributing
description: Real repository and documentation development commands, verification responsibilities and contribution boundaries.
---

Start with the implementation state, not an assumed application build. Rust core rules, independent draft DTOs/schema and a trusted-local-state-directory ownership guard exist. Other runtime modules, composition and clients remain ownership placeholders. No content application is runnable.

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

These checks cover dependency-free core rules, independent draft DTO/schema components and cooperating-process state-directory ownership. Offline validation requires the pinned toolchain and locked dependency graph to be fetched first. No server, authentication implementation, persisted profile or database is implied.

### Runtime ownership fixtures

The guard requires a trusted, stable, pre-existing local directory. It holds a private, non-Clone exclusive-lock handle and leaves the persistent `instance.lock` file in place on release. It is not an authentication, hostile-writer confinement or database-durability boundary.

The default runtime suite includes process tests and compile-fail rustdoc examples:

```sh
cargo test -p taviolo-runtime --locked --offline
```

The ignored IPC entry point is invoked by its parent tests. A separate ignored Windows file-symlink case requires privileges and must run explicitly on Windows:

```sh
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected --list
cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected
```

CI checks that discovery finds exactly one case and fails on setup or assertion errors; execution must report one passing test. Zero matches or a passing default suite are not verification of this case. See the [runtime fixture guide](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/tests/README.md). Linux/Windows development checks do not establish an installation-support matrix.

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

Browser tests serve the production build, not the development server. Pagefind's full index is generated during the build; use preview to test search accurately.

From the repository root, `pnpm --dir docs <command>` runs the same package scripts.

## Keep changes reviewable

Run the relevant lint, tests and build before a commit. Add repeatable tests for new behaviour and error paths. Record actual results; do not infer runtime compatibility from dependency names or directory placeholders.

Keep domain policy independent of runtime/UI frameworks. Adapters do not bypass authorisation, retention or durable execution semantics. Public APIs and migrations need reviewed compatibility together.

Never commit credentials, personal content, private service responses or machine-specific configuration. Source, useful technical guides, tests and safe fixtures must remain usable without private tooling.

## Licensing and reporting

An original-code licence has not been selected. Contribution/distribution terms must be established before accepting external code contributions; no open-source licence grant is implied here.

Report vulnerabilities through [the repository security policy](https://github.com/greyfoundry/taviolo/blob/main/SECURITY.md), not a public issue containing sensitive details.
