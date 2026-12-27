# CI and security workflows

- `ci.yml`: locked dependency installation, Markdown/JavaScript lint, repository-tooling tests and workflow-security auditing. Both native OS runners execute the pure core, runtime, offline composition and API suites; Windows link fixtures remain mandatory.
- `dependency-review.yml`: vulnerability review of pull-request dependency changes.
- `codeql.yml`: CodeQL for current JavaScript and GitHub Actions sources, including scheduled re-analysis.
- `docs-check.yml`: always-present, read-only pull-request documentation builds and pinned Chromium browser validation at both `/taviolo/` and the legacy `/` base.
- `docs-deploy.yml`: relevant-change automatic and main-only manual Pages deployment; read-only validation precedes an isolated OIDC deployment job.

Actions are pinned to full commit IDs. Jobs use bounded GitHub-hosted runners, explicit minimum token permissions and no persisted checkout credentials.

Rust build/security checks and artifact/release scans must accompany actual Rust source and release artifacts; no empty application scan is presented as a passing check.

The `github-pages` environment must independently allow the `main` branch only. See [documentation operations](../../docs/src/content/docs/documentation/deployment.md) for setup, manual deployment and rollback.
