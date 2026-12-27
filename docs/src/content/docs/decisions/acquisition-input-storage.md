---
title: Acquisition input storage
description: Why durable acquisition requests use scoped encrypted material under the installation owner, and what key recovery requires.
---

**Status:** Accepted for the implemented admission component. **Date:** 27 December 2026.

## Context

An acquisition address can contain credentials in its userinfo, path or query. Durable jobs need their original input after a restart, while job metadata and logs should expose only the information needed to operate the queue. Local desktop and unattended server operation share one authoritative Rust state owner.

## Decision

Keep scoped acquisition intent, idempotency and encrypted source material in the existing SQLite store. A single transaction checks the current grant and operator restriction, compares any original request and commits a ready intent with its input. No acquisition service, database writer or job broker is added.

The maintained high-level [Orion 0.18.2 authenticated-encryption API](https://docs.rs/orion/0.18.2/orion/aead/) owns nonce generation and ciphertext formatting. Taviolo adds application schema and scope validation around that API. It does not design cryptographic primitives. The selected features are `safe_api` and `zeroize`; the existing native dependency versions and features remain unchanged.

A fixed installation-local `acquisition.key` is initialized lazily under state ownership. Its generated key is independent of material and execution identifiers. Stable material identity and a separate execution incarnation allow future restore fencing without changing which key can read saved inputs. The encrypted envelope binds the material identity, job, principal, library, request key and request limits.

The key file contains raw key bytes and relies on the protected state directory. An operating-system account with access to both it and the database can read source material.

The current interface is trusted in-process composition. It does not authenticate a claimed principal or authorize network destinations. Application/transport authentication, credential-generation checks and connection policy must be composed at their actual admission and dispatch boundaries before remote exposure.

## Key lifetime and recovery

New-file initialization uses [atomic `create_new`](https://doc.rust-lang.org/std/fs/struct.OpenOptions.html#method.create_new), avoiding replacement of an existing file or link. Key bytes are written and [synced with their file metadata](https://doc.rust-lang.org/std/fs/struct.File.html#method.sync_all) before registration commits. Unix also syncs the containing directory, enforces private permissions and rejects multiple links. Windows uses regular non-reparse handles with write/delete sharing denied; the operator supplies a protected root ACL. Stable Rust's Windows metadata link-count API remains experimental, so this component makes no arbitrary hard-link detection claim there.

The filesystem and SQLite transaction have separate failure boundaries. An interrupted first registration can leave a valid orphan key, which is synced before reuse. A partial or malformed key is preserved and refused. A missing or mismatched registered key never causes automatic replacement. No code path deletes the original to retry initialization.

Metadata reads and ready-job cancellation remain available when source decryption is unavailable. Recovery requires stopping the owner and restoring a consistent original key and database backup. Protect complete backups containing both; an account that can read both can access saved sources. Encryption covers acquisition source envelopes. Password verifiers and sessions retain their existing storage designs.

File synchronization is an operating-system contract, not a certification of every filesystem or physical power-loss scenario. The state root and relevant parents must remain stable and protected from hostile writers. Network state directories remain unsupported. Native storage and power-loss qualification stay separate acceptance gates.

## Alternatives and consequences

- Plaintext source fields would expose credential-bearing addresses in database-only copies. Moving those bytes to another plaintext table would retain that exposure.
- Requiring manual source entry after each restart would prevent useful unattended recovery.
- Platform credential stores can later protect an installation key where their availability, persistence and recovery contracts are verified. They are not a mandatory desktop-service dependency for headless operation.

The chosen component adds a key backup/recovery obligation. It keeps one writer and a self-contained Rust runtime, while using an established bounded encryption API. Owned URI/key and plaintext buffers receive cleanup; parser, allocator and operating-system copies remain outside that guarantee.

This component admits durable work and records cancellation. Persistent attempt claims and leases hand off the selected source after commit, while retaining uncertain reservations across expiry/restart. The [native content adapter](/taviolo/decisions/native-verified-content) now verifies supplied bytes and binds completed assets to their original attempts. Production HTTP acquisition transport, safe cleanup/retry, restore orchestration and retention remain subsequent implementation. A successful admission or claim does not mean content was downloaded or verified.

## Verification and reversal

Fixtures cover scoped replay/conflicts, current grant denial, capacity and cancellation, shutdown/reopen, missing/wrong/partial keys, orphan reuse after statement and deferred-commit failures, context-mismatched ciphertext, file links and bounded special-file handling. These tests establish their stated boundaries; passing them is not a general security guarantee.

Migration 6 preserves the first five migration files and prior credentials/sessions. Older manifests refuse the new schema. A source revert alone is not a database downgrade or key recovery procedure. A future storage-backend change must migrate retained material and prove recovery before retiring old keys.

Primary API contracts above were reviewed on 26–27 December 2026. Reconsider this choice when supported platform key stores offer a clearer deployment/recovery contract, key rotation is implemented or measured source-crypto work warrants a separate bounded worker.
