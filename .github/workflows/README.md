# CI and security workflows

- `ci.yml`: locked dependency installation, Markdown/JavaScript lint, repository-tooling tests and workflow-security auditing.
- `dependency-review.yml`: vulnerability review of pull-request dependency changes.
- `codeql.yml`: CodeQL for current JavaScript and GitHub Actions sources, including scheduled re-analysis.

Actions are pinned to full commit IDs. Jobs use bounded GitHub-hosted runners, explicit minimum token permissions and no persisted checkout credentials.

Rust build/security checks and artifact/release scans must accompany actual Rust source and release artifacts; no empty application scan is presented as a passing check.
