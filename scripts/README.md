# Repository checks

Public, repeatable repository validation and its tests.

Install the pinned tooling with `pnpm install --frozen-lockfile --ignore-scripts`, then run `pnpm check`.

These checks validate documentation, tracked-file hygiene and workflow policy. They are not tests of an implemented Taviolo application.

The repository checker reads exact Git-index blobs rather than reopening checked filesystem paths. Stage intended changes before using it to validate a commit; lint and unit tests also check working source.

Root tooling pins a patched KaTeX through a parent-scoped pnpm override because the current math extension still requests the vulnerable release line. Compatibility tests exercise real Markdown linting, inline/display rendering and invalid-input handling. Remove the override when the parent supports a patched renderer; keep the regression checks. The root workspace configuration includes only the root tooling, not the independent documentation package.

The renderer pin uses the newest stable release eligible under pnpm's default 24-hour release-age policy; it does not exempt newly published versions from that policy.
