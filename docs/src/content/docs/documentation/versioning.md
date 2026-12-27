---
title: Versions and compatibility
description: The main-only documentation stream and the evidence requirements for immutable future release references.
---

Only **`main` development documentation** exists today. Source/provenance links identify the imported commit; there is no release selector with invented versions. The retained Pages header also labels its development stream explicitly.

## Current provenance

Development URLs track the reviewed `main` source. The shared deployment records each imported source commit in its provenance and uses it for source links. The retained Pages deployment records its checked-out commit in page metadata; workflow history links that build to its artifact and deployment result.

Edit links target current development source. They are not an assertion that the page describes a released application.

## First real release

Release documentation must come from an actual reviewed Git tag/release. Do not manufacture a version to populate navigation or satisfy a plugin.

The [Starlight Versions](https://starlight-versions.netlify.app/) plugin was previously evaluated for the legacy host. Its evaluated configuration required at least one archived version, so it was not installed for this unreleased project. That evaluation does not select a versioning implementation for the shared renderer.

When a real release exists:

1. Recheck the shared renderer's versioning approach, maintenance and compatibility.
2. Validate the actual tag and immutable commit.
3. Snapshot the release's authored content, navigation and associated assets.
4. Publish under a stable release-specific path and add the real version to navigation.
5. Verify historical links, references, search and source provenance.

Keep the standard authored content directory independent of host configuration so a maintained solution can be adopted without a custom version database or routing engine.

## Historical URLs are contracts

Once published, do not repoint an old release path to a different release or silently replace its content with `main`.

Necessary historical corrections require an explicit reviewed change identifying the release, reason and source commit. Retain traceable deployment history and preserve the original release identity.

## Compatibility is not one version number

Application releases, public API compatibility, clients, profiles, database schemas and integration contracts evolve independently.

A future release matrix must state the actual tested combinations and limitations. A documentation selector cannot imply that all clients, external engines and destination versions are mutually compatible.

## Generated references

OpenAPI and rustdoc references must be built from the corresponding release's real artifacts/source, not today's code placed under an old version label. See [API reference strategy](/taviolo/documentation/api-references).
