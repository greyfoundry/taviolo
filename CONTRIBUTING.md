# Contributing

Taviolo currently contains a directory skeleton and public ownership documentation. There is no runnable application, dependency lockfile, self-hosting package or application test suite yet.

## Repository checks

With a current compatible Node.js installation, lint the Markdown using:

```sh
npx --yes markdownlint-cli2@0.25.0 "**/*.md"
```

The repository configuration excludes local-only material. Review links and directory ownership alongside the lint result.

Build commands, repeatable application tests, fixtures and CI checks must accompany their implementation and remain available in the repository. Do not claim compatibility or test success from directory placeholders.

## Boundaries

Keep domain policy independent of runtime/UI frameworks. External adapters implement capabilities; they do not bypass authority, retention or durable execution semantics.

Never commit credentials, personal content, private service responses or machine-specific state.

## Licensing

An original-code licence has not been selected yet. Contribution and distribution terms must be established before accepting external code contributions.
