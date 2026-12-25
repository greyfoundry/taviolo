---
title: Deployment and rollback
description: Build and deploy the static documentation through guarded GitHub Pages workflows, with traceable recovery.
---

The documentation deploys as a static GitHub Pages site from this repository. Only `docs/dist/` is uploaded, not the repository root or development notes.

The configured repository target is `https://greyfoundry.github.io/taviolo/`. A configured target is not proof that a particular deployment succeeded: use the workflow's deployment result and the actual site.

## Automatic production deployment

The documentation deployment workflow runs for relevant changes on `main`: authored content, configuration, assets, dependencies, tests and deployment/validation workflows.

It performs a frozen independent install, checks, tests and production build. The deployment runs only after successful validation. GitHub's Pages metadata supplies the actual canonical URL and base path.

Production publication is limited to `main` by both workflow validation and the `github-pages` environment's branch policy. Production deployments are serialised; a failed build cannot replace a healthy site.

## Manual deployment

1. Open the repository's **Actions** tab.
2. Choose **Deploy documentation**, then **Run workflow**.
3. Select **main** and start the workflow.
4. Inspect the checks, immutable source revision and deployment URL in the result.

A dispatch from any other branch or tag must fail rather than quietly deploy or skip successfully. Manual runs rebuild the selected `main` commit; they are not an arbitrary-reference production bypass.

## Repository setup

Maintainers need the following GitHub settings:

- The organisation allows public GitHub Pages creation.
- Repository **Settings → Pages → Build and deployment → Source** is **GitHub Actions**.
- Environment **github-pages** allows the **main branch only**, with no wildcard or tag deployment rule.
- GitHub Actions permits the pinned actions used by the workflows.

There is no external deployment token. Read-only jobs install/build/test; only the deployment job receives `pages:write` and `id-token:write`. Pull requests never receive production deployment authority.

## Build metadata

The production workflow supplies:

- `DOCS_PRODUCTION=true`: requires a secure explicit host URL and makes production indexable.
- `DOCS_SITE`: the Pages `base_url`, including the project path.
- `DOCS_REVISION`: the exact checked-out commit.

Local and PR builds are no-index. To test project-path behaviour locally, set `DOCS_SITE` to a local URL with that path and rebuild; do not set the production flag for an HTTP preview.

Production URLs containing credentials, query parameters or fragments are rejected. The build records source provenance without machine-specific paths.

## Pull requests

**Documentation checks** validates an independent install, metadata/configuration, tests, production build and browser behaviour. It does not deploy production or execute untrusted code with deployment credentials.

A downloadable build artifact is not a hosted preview. Do not describe it as one.

## Rollback and failed deployments

For a content/configuration regression, create a reviewed revert of the responsible commit and merge it after checks. The normal `main` deployment then republishes the corrected tree.

For a transient deployment failure, rerun the failed workflow on the same reviewed commit or dispatch the current `main` workflow. Do not disable ref restrictions or deploy an arbitrary historical branch.

If a workflow itself is broken, repair/revert it through the same review path. Preserve the last healthy deployment while validation fails. Always verify the resulting URL and source revision after recovery.
