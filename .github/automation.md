# Repository automation

Repository CI and security workflows live in `workflows/`. Renovate manages dependency-version proposals; GitHub Dependabot handles vulnerability alerts and security-fix proposals.

Maintainers must enable the Renovate GitHub App for this repository. Do not enable a second version-update bot for the same dependencies.

Updates require passing checks and review; dependency changes are not automatically merged.

The existing Linux/Windows runtime matrix runs the complete runtime package plus explicit offline-command Clippy/tests. Its required context names remain unchanged. The separate mandatory Windows file-symlink gate still discovers and runs exactly one privileged fixture. New tests do not add deployment authority, credentials or action dependencies.
