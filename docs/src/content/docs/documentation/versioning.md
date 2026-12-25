---
title: Versions and compatibility
description: The main-only documentation stream and the evidence requirements for immutable future release references.
---

Only **`main` development documentation** exists today. The header shows this stream explicitly; it is not a release selector with invented versions.

## Current provenance

Development URLs track the reviewed `main` source. The deployment records the actual Git commit in page metadata, and workflow history links the build to its artifact and deployment result.

Edit links target current development source. They are not an assertion that the page describes a released application.

## First real release

Release documentation must come from an actual reviewed Git tag/release. Do not manufacture a version to populate navigation or satisfy a plugin.

The maintained [Starlight Versions](https://starlight-versions.netlify.app/) plugin was evaluated. Its current configuration requires at least one archived version, so it is not installed for this unreleased project.

When a real release exists:

1. Recheck plugin maintenance and compatibility with the locked site.
2. Validate the actual tag and immutable commit.
3. Snapshot the release's authored content, navigation and associated assets.
4. Publish under a stable release-specific path and add the real version to navigation.
5. Verify historical links, references, search and source provenance.

Keep the standard Starlight content layout now so a maintained solution can be adopted without a custom version database or routing engine.

## Historical URLs are contracts

Once published, do not repoint an old release path to a different release or silently replace its content with `main`.

Necessary historical corrections require an explicit reviewed change identifying the release, reason and source commit. Retain traceable deployment history and preserve the original release identity.

## Compatibility is not one version number

Application releases, public API compatibility, clients, profiles, database schemas and integration contracts evolve independently.

A future release matrix must state the actual tested combinations and limitations. A documentation selector cannot imply that all clients, external engines and destination versions are mutually compatible.

## Generated references

OpenAPI and rustdoc references must be built from the corresponding release's real artifacts/source, not today's code placed under an old version label. See [API reference strategy](../api-references/).
