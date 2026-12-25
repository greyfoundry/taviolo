# Repository checks

Public, repeatable repository validation and its tests.

Install the pinned tooling with `pnpm install --frozen-lockfile --ignore-scripts`, then run `pnpm check`.

These checks validate documentation, tracked-file hygiene and workflow policy. They are not tests of an implemented Taviolo application.

The repository checker reads exact Git-index blobs rather than reopening checked filesystem paths. Stage intended changes before using it to validate a commit; lint and unit tests also check working source.
