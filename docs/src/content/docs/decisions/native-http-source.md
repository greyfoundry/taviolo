---
title: "ADR: Owned native HTTP acquisition"
description: Connection policy, request ownership, bounded streaming and trust choices for Taviolo's native HTTP source.
---

**Status:** Accepted for native composition. **Date:** 27 December 2026.

Use one owned Rust HTTP source to stream bounded bytes into the existing native content adapter. Keep domain state, leases and durable completion in the existing SQLite authority. This adds actual source acquisition without exposing a listener, second scheduler or production BEAM runtime.

## Context and requirements

The stored-content foundation already separates durable intent, execution leases, native stages and verified asset publication. Acquiring a URL must preserve those boundaries while containing slow sources, redirects, malicious responses and cancellation. An active request is an I/O activity, not an OS worker: one runtime can coordinate many requests. Resource-driven dispatcher scaling and subscription capacity remain separate work.

## Decision and alternatives

One non-clone owner joins one OS thread running a current-thread Tokio runtime, a bounded command channel and an owned asynchronous request collection. Each active request holds one permit. A borrowed blocking reader uses a one-credit output bridge, so slow native storage backpressures its stream without blocking other requests. Connection and body futures are owned together; cancellation drops actual networking before acknowledgement. Native file/hash work stays on the caller's owned blocking context.

Use the existing Hyper HTTP/1.1 and Rustls stack, Hickory asynchronous DNS, explicit connection policy and pinned root data. A higher-level client could reduce protocol code, but the present boundary needs actual numeric peer selection and a qualified joined connection lifetime. Unqualified convenience-client drivers and blocking system DNS would obscure that lifetime. One thread per source would scale with queued configuration instead of active work. A BEAM coordinator adds packaging/protocol ownership without demonstrated benefit for this slice; the [runtime decision](/taviolo/decisions/runtime-and-coordination) remains unchanged.

This is architectural judgement informed by the current repository, not a claim that Hyper is universally faster than other clients or Rust faster than BEAM. HTTP/2, connection pooling, proxies, resume, cookie/auth acquisition and automatic dispatch are intentionally unimplemented capabilities with separate acceptance requirements.

## State, failure and security boundaries

`acquire` reloads the original encrypted request using the exact current lease and compares it with the supplied claim before any HTTP connection. Current grants and lease state are rechecked at connection/redirect boundaries and during work. Native append/seal/finalization checks remain authoritative, including when revocation races with source completion. The source cannot invent a successful asset or retire reservations from a byte receipt.

Trusted host policy selects port ceilings and exact origin/address pins. Ordinary destinations must resolve entirely to allowed public addresses. Pins authorize specific LAN/VPN services and bypass DNS; they do not broaden arbitrary requests to the private network. Legacy/mapped IPs are canonicalized. Selected numeric endpoints and actual peers must match. Every redirect is checked again; HTTPS downgrade is denied. Known metadata and link-local endpoints remain denied. Network-layer controls are still necessary against hostile routing and deployment-specific services.

The adapter sends GET with identity encoding and no ambient proxy/cookie/credential forwarding. URL userinfo, unsupported content encoding and unsolicited partial responses are refused. Header/parser/URL/answer counts, active reads, chunks, actual total bytes and phase/idle/total deadlines are bounded. Slow consumers count toward the total deadline. Fixed errors expose no sensitive source values or server error bodies. Retry-After is an observation capped at one day, not a retry schedule.

Failure never silently marks work successful. Cancel/drop/owner shutdown stop and acknowledge owned networking. Partial files and reservations remain retained; safe cleanup/retry and streaming recovery need further implementation. Prepared native work uses existing verified recovery. Database transactions do not make network/filesystem effects atomic, and there is no exactly-once promise across remote systems.

## Trust, packaging and maintenance

Normal Rustls certificate/hostname checks use the existing provider and safe protocol versions. Bundled Mozilla roots allow self-contained offline installation; bounded operator DER roots support private services. Bundled roots require application security updates and do not reproduce OS revocation, enterprise trust constraints or platform policy. An OS-native verifier may be reconsidered after platform/package qualification. No verification bypass, global trust mutation or manually installed runtime is introduced.

Root data is redistributed under CDLA-Permissive-2.0 with its full licence in the component. Hickory and root-data versions are pinned; the dependency graph adds resolver/platform dependencies without replacing existing native TLS/SQLite versions. Feature expansions and transitive code still need ordinary audit/update review. This source does not establish clean-machine, NAS, supported-platform or installer-size qualification.

## Evidence and validation

**Upstream facts:** [Hyper's client connection API](https://docs.rs/hyper/1.13.1/hyper/client/conn/http1/index.html) separates the sender and connection future. [Tokio's current-thread runtime](https://docs.rs/tokio/1.55.0/tokio/runtime/index.html) multiplexes asynchronous work; blocking native work must be kept outside its polling thread. [Hickory](https://docs.rs/hickory-resolver/0.26.4/hickory_resolver/) supplies asynchronous resolution. [Rustls](https://docs.rs/rustls/0.23.49/rustls/) and [webpki-roots](https://docs.rs/webpki-roots/1.0.12/webpki_roots/) document normal verification and the limitations of bundled roots. Sources accessed 27 December 2026; exact pinned source controls API compatibility where latest documentation differs.

The policy uses [IANA IPv4](https://www.iana.org/assignments/iana-ipv4-special-registry/iana-ipv4-special-registry.xhtml) and [IPv6](https://www.iana.org/assignments/iana-ipv6-special-registry/iana-ipv6-special-registry.xhtml) special-purpose registries and [OWASP SSRF guidance](https://cheatsheetseries.owasp.org/cheatsheets/Server_Side_Request_Forgery_Prevention_Cheat_Sheet.html). Exact CGNAT pins accommodate [Tailscale addresses](https://tailscale.com/docs/concepts/tailscale-ip-addresses); metadata exclusions include the [Alibaba endpoint](https://www.alibabacloud.com/help/en/ecs/user-guide/customize-the-initialization-configuration-for-an-instance). These are reviewed policy inputs, not an exhaustive proof of safe deployment routing. Accessed 27 December 2026.

**Repository results:** controlled fixtures exercise real HTTP/TLS acquisition into verified native assets and offline reads after the source closes, as well as trust/name/expiry failures, IPv6, redirect denial, framing/byte limits, grant revocation, held-reader concurrency and owned cancellation. Unit fixtures cover mixed DNS answers, canonical peer equality, explicit EOF and monotonic deadlines. A changed-source regression showed why a valid lease alone was insufficient; the existing owner now reloads and binds the original intent. These are correctness observations rather than throughput or capacity benchmarks. Commands and exact scope are in the [component contract](https://github.com/greyfoundry/taviolo/blob/main/crates/taviolo-runtime/src/sources/http/README.md).

## Consequences, rollback and reconsideration

Stopped request receipts follow release of request-owned transport capacity and closure of output. A deterministic unit fixture holds the producer frame after delivery and verifies capacity is already reusable. The shared-worker integration fixture uses bounded release channels and an owned-child assertion-failure regression so a failed parent assertion cannot strand readers during unwind. Its original admission, backpressure and cancellation checks remain required. These receipts do not establish remote exactly-once execution or release native storage reservations.

There is one production runtime and no new schema migration. Removing the source adapter leaves durable intents and stored assets accessible through existing APIs; interrupted attempts still need their original recovery rules. Do not erase files or retire reservations merely to roll back execution.

Explicit partial reconciliation/cleanup and [joined native execution](/taviolo/decisions/joined-http-execution) now compose this source. Next work includes persisted source/rate policy, admission based on disk/network/CPU pressure and real acquisition workloads. Reconsider pooling/HTTP versions after measured connection costs, native trust after platform requirements, and a BEAM component only after equivalent durable workloads demonstrate a material operational benefit. Full-disk/power-loss campaigns, long endurance, total memory/disk quotas, public-source compatibility and automatic scaling remain unresolved qualification.

## Source policy follow-up

The later [persistent source cooldown decision](/taviolo/decisions/persistent-source-cooldowns) adds schema11 response receipts, scoped host/job restrictions and checked local administration through the existing store. Its enforcement preserves long delays beyond the bounded HTTP error diagnostic and defers claims and actual connections. Earlier statements here deferring persistence describe this decision's original scope. Automatic retry, measured adaptive scaling and unattended hosting remain separate work. Schema11 requires its own upgrade/rollback boundary; do not downgrade an upgraded installation with an older manifest.
