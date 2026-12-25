# Repository automation

Repository CI and security workflows live in `workflows/`. Renovate manages dependency-version proposals; GitHub Dependabot handles vulnerability alerts and security-fix proposals.

Maintainers must enable the Renovate GitHub App for this repository. Do not enable a second version-update bot for the same dependencies.

Updates require passing checks and review; dependency changes are not automatically merged.
