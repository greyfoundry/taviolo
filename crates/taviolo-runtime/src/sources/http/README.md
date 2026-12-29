# Native HTTP source

`HttpSourceOwner` provides bounded HTTP/1.1 byte acquisition for trusted native composition. It does not expose a route, CLI downloader, subscription dispatcher or new job authority. Call its blocking methods from an owned blocking context; never block an async runtime or the SQLite owner with them.

## Ownership and admission

One non-clone owner starts one joined OS thread and a current-thread Tokio runtime. A bounded command channel feeds an owned collection of asynchronous requests. Many I/O requests share this worker; each active request consumes one permit, not a thread. Request capacity is 1..256. Health reports are observations, not admission permits or throughput guarantees.

`read(SourceUri, NonZeroU64)` returns a reader borrowing the owner. `next_chunk` returns offset-labelled chunks of at most 256 KiB. Each stream has one queued output credit; a stalled reader backpressures that stream without blocking the shared worker. HTTP parser buffers, DNS answer counts, headers and deadlines are bounded separately. TLS, kernel and resolver allocations are not a total memory quota.

`HttpRead::take_response_location` transfers the final accepted HTTP(S) response target once as an owned redacted `SourceUri`, including redirects to another explicitly allowed origin. Use its private exposure as a supplied document's retrieval base; the initial request address may differ. The existing URI-free Copy response/completion metadata remains unchanged. Taking the location consumes no body bytes, releases no execution authority and supplies no completion proof. Read explicit EOF and acknowledge completion before treating the document as complete; unread finish, cancel and drop keep the same stopped/join contract. Keep exposed addresses out of logs and public state.

Positive completion requires explicit consumed EOF and a stopped receipt matching the byte count/status/redirect count. Channel closure, truncated framing, cancellation and unread completion never imply success. Reader drop cancels and waits for its request to stop. `stop` closes admission and requests cancellation; `shutdown` drains accepted networking and joins the runtime thread. It does not close the independent store. The HTTP connection future is polled alongside body work and is dropped before completion; it is never detached.

A stopped receipt follows closure of request-owned output and release of its request-capacity permit. Its consumer can reuse that capacity while the producer frame finishes returning. Health remains a concurrent observation; native file ownership and durable job/byte reservations have separate lifetimes.

`acquire(&LocalContent, AcquisitionClaim)` reloads the original protected intent through the existing database owner and compares its current record/source/bounds before connecting. It checks current lease ownership and grants before each connection/redirect, renews during work and copies into the existing native stage on the caller's blocking context. Native sealing, readback, publication and finalization still require their own current checks and private evidence. A source receipt alone cannot complete a job.

## Configured feed observations

`observe_feed` composes the [native feed-run ownership contract](../../persistence/acquisitions/cycles/feed_runs/README.md) with this same worker. It accepts an exact native lease rather than an arbitrary caller address, rechecks its original input before connecting and retains current scope/enable/bounds checks through redirects and renewal. The blocking consumer borrows `StoreOwner` until networking has stopped and its bounded document observation has been acknowledged. One native dispatch marker prevents duplicate readers for a generation.

Only positively acknowledged stopped requests can produce its private completion input. A complete source page and stopped generation commit together; interrupted or unresolved documents cannot create an empty checkpoint. Source continuations remain explicit protected navigation, and host eligibility is an explicit callback decision. This helper observes one document and starts no media transfer or automatic subscription loop. Source-wide discovery cooldown events retain distinct feed provenance. Actual feed 429/503 feedback also gates acquisition jobs through the existing exact-host eligibility path, and acquisition-origin host feedback gates feed selection and connections. Redirect delays remain source-specific. Source-wide, shared feed-host and acquisition-origin clears retain their separate scopes and revisions.

## Connection policy

Build `NetworkPolicy`, `HttpDns` and `HttpTrust` from trusted host configuration. Untrusted download requests must never choose these policies. Numeric port ceilings allow 1..64 entries. Up to 128 exact scheme/host/port bindings can each pin 1..16 numeric endpoints. Pins bypass DNS; they do not grant access to unrelated origins or ports. Loopback, RFC1918, ULA and CGNAT destinations need explicit pins. Known metadata addresses and link-local/reserved destinations remain rejected even by pins. CGNAT pins support operator-controlled VPN endpoints; they do not establish the destination's identity or network isolation.

Unpinned destinations use conservative public-address exclusions checked against IANA. All returned addresses are validated before any connection. Connections use the selected numeric endpoint directly and verify the actual peer; TLS uses the original hostname. Redirects repeat policy checks, are capped at 10 and cannot downgrade HTTPS to HTTP. This prevents ordinary resolve-then-resolve connection gaps; it does not certify routing, NAT, transparent proxies, host compromise or all provider-specific internal services. Deployments still need an appropriate egress boundary.

Hickory supplies owned asynchronous DNS with bounded lookup time, attempts, cache and answer counts. Trusted system resolver configuration is read once; explicit numeric UDP/TCP servers are supported. Hosts-file lookup, platform NRPT/split-DNS equivalence, encrypted DNS and scoped IPv6 DNS endpoints are not implemented. Numeric and pinned sources remain usable if system DNS configuration is unavailable. A pin to an internal service still requires a valid TLS hostname/chain when using HTTPS.

## TLS, HTTP and limits

Rustls uses its normal AWS-LC provider, safe protocol versions, certificate-chain and hostname validation. The default trust store is pinned Mozilla root data from `webpki-roots`; app dependency/security updates must refresh it. Explicit bounded DER roots can replace or augment the bundle without changing verification. This is not OS-native enterprise trust or platform revocation checking. No global trust settings are changed. Redistribute the [CDLA-Permissive-2.0 root-data licence](licenses/webpki-roots-CDLA.txt), also available through `HttpTrust::bundled_data_license`.

GET sends identity encoding and no ambient proxy settings, cookies, HTTP credentials or referrer. URL userinfo is rejected. Sensitive queries stay in the protected intent and are not included in fixed diagnostics. Fragments never reach the request. Encoded bodies and unsolicited 206 responses are rejected until explicit decode/resume contracts exist. Redirect targets never inherit authentication.

| Limit | Bound |
| --- | --- |
| Active requests per owner |1..256 |
| Source URL / redirect location |8KiB |
| Response headers |64 fields /16KiB |
| HTTP parser buffer |64KiB |
| DNS answers |16 |
| DNS/connect/TLS/header deadline |1ms..120s per phase |
| Body idle deadline |1ms..600s |
| Whole request deadline |1ms..7days, includes backpressure |
| Redirects |0..10 |
| Retry-After error diagnostic |0..86400 seconds |

Content-Length preflight does not replace actual-byte accounting. Chunked and close-delimited bodies are bounded by bytes received. Fixed errors contain no remote error bodies, URLs, headers or underlying chains. `HttpStatus` reports bounded Retry-After metadata; it does not schedule retries or promise recovery after that delay.

`acquire` durably records 429/503 feedback for the actual responding host within the original principal/library pair. Recognized redirect delays restrict only that job and return before contacting the target. Enforcement preserves valid delays beyond the diagnostic cap, uses 60 seconds for absent/invalid 429/503 values, and requires manual clear for ambiguous duplicate or unrepresentable delays. Zero/past values add no delay. Current grants, leases and actual-host/job policy are checked before DNS and each connection. Low-level `read` has no installation store and returns redirect deferral without claiming durable policy. No automatic retry or attempt retirement is introduced. See the [policy contract](../../../../../docs/src/content/docs/decisions/persistent-source-cooldowns.md).

Only committed feedback survives restart; process death between response receipt and persistence remains a gap. Persistence failure stops coordinator admission and preserves uncertain work. Metadata inspection and revision-checked local clear do not require source-key access or change native charges. Cleared and observation history currently accumulate without pruning.

## Recovery and verification

Network errors, stop, cancelled/revoked claims and native I/O failures never become successful assets. Partial stage files and their reservations remain retained. After `acquire` has returned or its owned blocking task has joined, the [native partial reconciliation API](../../content/README.md#stopped-partials-and-explicit-retry) can record cancellation/failure or request a new fenced retry. It preserves the old bytes and their charge. This source does not delete partials, retry automatically, resume ranges or enforce free-disk quotas. Use verified prepared-result recovery for prepared native work. Explicit native cleanup is separate from source execution. The [joined execution run](../../execution/README.md) composes reusable native contexts, lease renewal, admission and actual joins around this source.

Run `cargo test --locked -p taviolo-runtime --test http_acquisition`, the runtime source/persistence unit suites, full workspace tests, formatting and strict Clippy. Controlled local fixtures cover actual HTTP/TLS-to-native storage, source-offline reopening, malformed framing/byte limits, exact-intent binding, normal TLS trust/name/expiry, redirects, IPv6, concurrent held reads, overload, cancellation, deadlines and grant revocation with retained partial bytes. DNS fixtures answer locally; no public websites are load-tested. These are correctness tests, not supported-capacity, HTTP-throughput or endurance benchmarks. See the [architecture decision](https://greyfoundry.github.io/taviolo/decisions/native-http-source/).

`observe_opds12_run` reads the original configured XML document through this same joined worker and native run owner. It preserves the actual final base, complete original bounded bytes and all eight original parser ceilings. A private stopped proof records separate native HTTP evidence without changing supplied document custody into provider exhaustion, canonical progress or capture permission. Current leases, grants and shared source/exact-host restrictions gate each hop; unacknowledged stop or policy outcomes retain uncertainty and reservation. Exact current-runtime replay and cold metadata receipts do not redispatch.
