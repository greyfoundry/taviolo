# Taviolo documentation

Authored source for the shared Greyfoundry documentation site, with an independently installable Astro/Starlight host retained during cutover. The legacy host has its own package manifest, lockfile, pnpm configuration, assets, tests and static build output. It does not require installing the root tooling package. The shared importer consumes the same pages and public assets through [the source manifest](../.greyfoundry/docs.json); no second authored copy or standalone Fumadocs app is maintained here.

## Develop

Use Node from the repository's `.node-version` and pnpm 12.30.1:

```sh
cd docs
pnpm install --frozen-lockfile --ignore-scripts
pnpm dev
```

## Verify and preview

```sh
pnpm check
pnpm test
pnpm build
pnpm exec playwright install chromium
pnpm test:browser
pnpm preview
```

Browser tests start a static preview automatically. Build first: Pagefind indexes during the production build. From the repository root, prefix commands with `pnpm --dir docs`.

Astro permits one preview per project. Before browser tests, stop an existing preview with `pnpm exec astro preview stop`; the test runner does not forcibly replace a preview you started.

## Source and operations

- [Scope](src/content/docs/overview.md), [status](src/content/docs/status.md) and [architecture](src/content/docs/architecture.md).
- [Authoring, navigation and components](src/content/docs/documentation/authoring.mdx).
- [Deployment, manual operation and rollback](src/content/docs/documentation/deployment.md).
- [Versioning and compatibility](src/content/docs/documentation/versioning.md).
- [Future OpenAPI and rustdoc integration](src/content/docs/documentation/api-references.md).

Public content lives only under `src/content/docs/`. Deploy `dist/` only; do not publish the repository root. The configured GitHub Pages target is `https://greyfoundry.github.io/taviolo/`; workflow results establish deployment success.

Local/PR builds are no-index. Production requires `DOCS_PRODUCTION=true`, actual `DOCS_SITE` from Pages metadata and `DOCS_REVISION` from the checked-out commit. Source identifiers and URLs are validated before use.

The only documentation stream is `main`. There is no released content application or supported installer/API/integration to document yet.

## Dependency choices

The temporary `legacy-portable.mjs` adapter translates shared component names and `/taviolo` links only during legacy rendering. `@astrojs/markdown-satteri` 0.5.1 and `satteri` 0.11.7 are explicit build/test dependencies promoted from the existing locked graph; no additional compiler or package version was introduced. Actual compiler tests and the unchanged browser suite exercise the bridge. Keep the Pages publication guards intact until shared preview qualification and coordinated retirement.

Starlight supplies MDX, Expressive Code, Pagefind and sitemap integration. Do not add duplicate integrations. The scoped MDX 8.1.6 override keeps its Satteri peer compatible with Starlight 0.43's 0.4 line; remove it when Starlight supports the newer peer. TypeScript 6 is the latest supported major for the checker. Public Sans is self-hosted with its OFL notice in `public/licenses/`; the selected release respects pnpm's release-age policy.

Parent-scoped SVGO selector overrides avoid known vulnerable CSS/DOM parser ranges. Tests exercise the actual optimizer's nested selectors, paint references and invalid-input handling. Remove these overrides once SVGO adopts patched compatible ranges; do not suppress the dependency audit.

Peer dependencies are strict and checked explicitly in CI. Renovate's docs-only compatibility ceilings retain TypeScript 6 until the checker supports 7, and MDX below 8.2 until the current Starlight/Satteri constraint is removed. Re-evaluate the ceilings with their parent updates rather than disabling valid dependency updates or accepting peer warnings.
