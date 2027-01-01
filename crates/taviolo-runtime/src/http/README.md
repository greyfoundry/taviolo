# Browser session HTTP mapping

`BrowserAuth` maps discovery and browser session requests to the installation's native `SessionService`. It builds an Axum router without binding an address. Embedded callers keep using the native service directly. The host supplies authenticated HTTPS or a separately verified trusted adapter; origin validation checks request metadata and does not establish actual TLS.

Construct one `BrowserAuth::new(sessions, canonical_https_origin, requests_per_minute, max_in_flight)` per installation and share its clones/router views. The origin is an explicit canonical HTTPS origin without a trailing slash, user information, path, query or fragment. Admission requires 1-6000 eligible requests per minute and 1-64 requests in flight. Limits have no implicit defaults.

| Method | Route | Behavior |
| --- | --- | --- |
| GET | `/api` | Protocol/capability discovery and a local-password setup signal, without account names/counts, private hostnames or engine inventory. Setup/recovery remains OS-authorized administration. |
| POST | `/api/v1/session` | Strict JSON login, maintained password verification, current-generation session issuance and a secure cookie. |
| GET | `/api/v1/session` | Current authentication state and absolute expiry. Missing/malformed/unknown/expired/revoked credentials return `authenticated: false`; invalid supplied cookies are cleared. |
| DELETE | `/api/v1/session` | Idempotent logout for the supplied cookie, deletion cookie and 204. Other sessions survive. |

Successful login generates a fresh library session ID and retires a supplied prior session after the new state is verified. Request-supplied IDs never select the newly issued session. Current retained-session limits still apply; logout may be required before another login at capacity. A failed response or connection can follow an issued session, which remains bounded by native retention/expiry/maintenance. Lost delivery and uncertain state failures do not prove that no commit occurred.

## Optional queue observation

`BrowserAuth::new_with_http_queue(sessions, origin, requests_per_minute, max_in_flight, operator_permits)` explicitly adds `http-queue-read-v1` to discovery and enables `GET /api/v1/libraries/{library}/http-jobs?after=0&limit=50`. The existing constructor remains session-only. The operator decision is trusted host configuration, never a request field. This constructor binds no address and does not start a transfer.

The library is a positive canonical decimal native identifier. Both query fields are required exactly once, with no other fields: `after=0` starts a page, a positive acquisition ID continues it, and `limit` is 1-255. Identifiers are bounded by the native signed 64-bit range; the ASCII query is at most 64 bytes. Existing routes continue to reject queries.

Each read restores the ordinary native session, checks the current library grant and operator decision, and reads through that same installation owner using the existing bounded queue projection. The principal comes from the session. Current revocation, password-generation changes, fixed expiry and logout still apply. Missing/inactive sessions return 401; a denied current grant/operator decision returns 403; unavailable state returns a value-free 503. A read is an observation, not permission for a later effect.

The response is the existing v1 `HttpQueuePage`: decimal strings retain identifier/byte/time precision, explicit nullable continuation distinguishes the end, and existing lifecycle/blocked states keep their established meaning. Paging is live, not a snapshot or cross-page consistency guarantee. No source URL, source key, attempt identity, progress percentage, paused state or offline-availability claim is added. A source key is unnecessary for this metadata-only read. The host still owns native shutdown and acknowledgment.

`browser_queue.rs` uses owned synthetic in-process state to cover scope, pagination, source independence, restoration, ordinary expiry/logout/password updates, current grants, opt-in configuration and closed-owner errors. These checks do not qualify a real browser UI or a deployed host.

## Optional single-job observation

The same `new_with_http_queue` configuration also advertises `http-job-read-v1`
and enables `GET /api/v1/libraries/{library}/http-jobs/{job}`. Both handles are
positive canonical decimal identifiers bounded by the native signed 64-bit range.
This resource accepts no query fields and supports no mutation methods. The
session-only constructor exposes neither the route nor its capability.

Reads use the same normal session restoration, current CreateJob grant, trusted
operator decision and native owner as the queue. A present own job returns
`HttpJobObservation` with required `api_major: 1` and `entry`, using the identical
safe entry projection and lifecycle vocabulary as the queue. Missing or foreign
records under an otherwise permitted library return 404 `not_found`; missing or
inactive sessions return 401, denied scope/operator decisions return 403, and
unavailable native state returns a value-free 503. Errors are problem responses,
never fabricated job states or partial metadata. Existing no-store, nosniff,
request IDs and shared admission limits apply. A read grants no later effect.

`http_job_observation.rs` exercises the real router and blocking native SDK with
owned synthetic state, including cold key-independent restoration and exact
queue/SDK parity after acknowledged owner closure. It retains ordinary grant
changes/logout, opt-in configuration and unavailable-owner behavior. No source
is contacted. These checks do not qualify a product browser, hosted deployment,
mutation API, event stream or complete stable public contract.

## Request boundary

The configured authority must match Host/URI authority. Host comparison tolerates case and an explicit standard 443 port; conflicting/missing authorities and non-HTTPS absolute URIs deny. Query strings are rejected except for the explicitly enabled and bounded queue target above. Forwarded and X-real-IP headers are rejected until an explicit trusted proxy adapter exists; this router never infers scheme, identity or caller IP from them. Authorization headers belong to a future separately scoped native/device/API credential path and are rejected here.

Supplied Origin must exactly match the configured origin. Login/logout additionally require Origin and `X-Taviolo-Request: 1`. Login accepts `application/json` with optional UTF-8 charset forms, with strict unknown/duplicate fields. Simple form/text requests and cross-origin preflights deny, and no CORS permission headers are installed. Supplied fetch-site metadata accepts same-origin/none only. Header/body/origin policy precedes password work or session mutation. Cookie attributes alone are not the CSRF boundary.

Requests allow at most 32 header values/8192 name/value bytes, a 2048-byte path and 512-byte URI authority. Login bodies are limited to 8192 bytes with a five-second collection deadline; other methods require empty bodies. Ambiguous/duplicate content lengths, length/transfer-encoding conflicts and actual-length mismatches deny. The listener must separately bound parsing, network reads, connections and TLS before requests reach this router.

Eligible requests share a maintained fixed-state nonwaiting rate limiter and an immediate concurrency lease across all clones. No per-IP/user map, admission waiter queue or cleanup task is created. Cancellation releases the HTTP lease; native password workers and admitted SQL operations retain their own cleanup/ownership guarantees. Body/handler lifetime occupies the lease. Rate/concurrency rejection returns 429 with conservative retry advice. This is a global application bound, not a complete per-account/IP abuse or network-exhaustion policy.

## Cookie, secret and response handling

The cookie is `__Host-taviolo-session`, explicitly Secure/HttpOnly/SameSite Strict/Path `/`, without Domain. Expires comes from the fixed native session lifetime; restore never renews it. Duplicate/malformed auth cookies deny/clear rather than selecting ambiguous authority. Cookie parsing/building uses the maintained cookie library. Credential-bearing headers are marked sensitive for standard debug formatting; bearer values appear only at the explicit Set-Cookie transport boundary.

The independent API request wrapper owns bounded password input with redacted Debug and no ordinary serialization. Runtime moves its allocation directly into `Password`; transport/parser/library/caller copies are outside owned-buffer zeroization. Passwords/bearers are absent from response bodies, URLs, diagnostic IDs and raw error sources. Responses use no-store and nosniff. Diagnostic IDs are bounded router/process-local sequences, not credentials or global identifiers.

Wrong/unknown/disabled passwords share 401 metadata. Input/media/boundary/size/deadline/admission errors use fixed 4xx classes; state/commit/closure failures map to 503 without database/parser/hostname details. HEAD follows HTTP's empty-body rule. Current session status is an observation; protected application operations still require current scope/effect-time checks.

`browser_auth.rs` exercises actual router login/cookie replay/logout, discovery, password reset/revocation, expired persisted state, JSON/header/origin/proxy bounds and statement/deferred-commit failures. Unit fixtures use maintained fake rate clocks and Tokio paused time for clone-shared budgets, pending bodies and cancellation. These in-process checks do not certify browser enforcement or TLS hosting. Native listener checks are described below. Server CLI/configuration, real-browser enforcement, trusted proxy composition, session-management UX, separately scoped device/API credentials and external-provider references remain required work.

## Native TLS listener

`TlsIdentity::from_files(certificate_chain, private_key)` loads explicit operator-controlled regular PEM files, with limits of 262144 certificate bytes, 65536 key bytes, 16 certificates and exactly one supported unencrypted private key. Normal filesystem aliases follow the selected target; Unix nonblocking opens reject FIFOs. The operator must keep local sources stable and protect key permissions. Loading is synchronous startup work and does not bound filesystem latency. Owned input/decoded-key staging is zeroized; upstream parser/provider copies and the active library key are outside that guarantee.

Rustls checks certificate/key consistency using its built-in AWS-LC provider and safe protocol defaults, without installing a process-global provider or changing algorithm ordering. That check does not certify client trust, hostname coverage, expiration or renewal. Supply the appropriate certificate chain and distribute private-CA trust through an explicit operator process when needed. Renewal requires a new identity and listener restart; there is no ACME, hot reload or cleartext fallback. Dependency distributions retain their own licences, including AWS-LC's combined notices and any bundled native objects.

On a Tokio runtime with I/O and timers enabled, bind `BrowserServer::bind(address, identity, max_connections).await` with an explicit numeric address and 1-1024 connections. Port zero is available for caller-controlled ephemeral listeners; `local_addr()` explicitly returns the selected address. `serve_until(auth, shutdown).await` requires a real `BrowserAuth`; no connection is serviced before this future is polled. The host retains its `StoreOwner` while serving and separately awaits native shutdown afterward. Native embedding still needs no HTTP listener.

Every accepted connection, including handshakes, occupies one owned future. Excess sockets close immediately without an admission waiter or application response. The OS manages its own backlog. Rustls/Tokio provide TLS, and Hyper parses HTTP/1.1 with a five-second header deadline, 32 fields and a 16KiB parser buffer. Handshakes have five seconds, then HTTP has at most 30 seconds. BrowserAuth retains its stricter decoded request limits. Only HTTP/1.1 is advertised; keep-alive, upgrades and HTTP/2 are disabled in this listener. Parser failures can close the connection or use Hyper's fixed HTTP error responses before application problem metadata exists.

Shutdown stops accepting first, drains existing connections for at most ten seconds and drops remaining futures/sockets before returning. Network work has no detached connection tasks. Forced closure may interrupt response delivery without a graceful TLS close. Cancelling/dropping serving also drops owned network state; it neither rolls back admitted native work nor acknowledges database shutdown. Preserve native ownership until `StoreOwner::shutdown().await` confirms cleanup. Never infer that a disconnected login failed to issue a session.

`tls_server.rs` uses generated test certificates with normal native hostname/trust verification and actual TCP: login/logout/revocation, plaintext denial, parser/router bounds, saturation/recovery, cancellation, graceful draining and separate native ownership. Private paused-time duplex tests verify handshake/header/HTTP/drain deadlines and dropped ownership. No test changes global OS trust. These tests establish the stated native integration, not actual browser cookie enforcement, a supported deployment profile or a released server command.

The blocking native SDK's [`serve_browser_until`](../execution/native/README.md#owned-browser-host)
composes this existing listener, one password/session/router instance and the
prepared store with an explicit caller readiness callback and shutdown future.
It acknowledges native store closure after transport completion, including typed
startup or readiness errors. The lower-level constructors retain their existing
contracts; no new TLS/session policy, implicit authority or executable server
configuration is added. `browser_host.rs` tests that composition using owned
loopback fixtures, normal TLS verification and persisted session restoration.

## Draft service description

The independent API crate's `browser_service_schema(http_queue)` and reviewed
[OpenAPI artifacts](../../../../contracts/openapi/README.md) describe the explicit
session-only or queue-enabled routes above. `browser_contract.rs` consumes those
methods, paths, response models and headers against the actual in-process router.
The description supplies no host address, authority, TLS guarantee or complete
stable API; native ownership, current grants and all boundary policy stay here.

## Explicit queue control

`BrowserAuth::new_with_http_queue_control` is a separate trusted composition
with the same arguments and shared boundary/resource policy as the read-only
constructor. It enables both reads plus `http-job-cancel-v1` and
`POST /api/v1/libraries/{library}/http-jobs/{job}/cancel`. Session-only and
`new_with_http_queue` callers gain no write route or cancellation capability.

Send an empty body with `Content-Type: application/json`, the exact canonical
`Origin`, `X-Taviolo-Request: 1` and the normal session cookie. No query, caller
identity or source material is accepted. Session binding, current credential
generation, expiry, library grant and explicit operator permission are checked
in the same owned transaction as the existing native cancellation policy.
Missing sessions return 401, denied current scope 403, absent scoped jobs 404,
and unavailable/uncertain state 503; shared busy admission returns 429.

The 200 response is the existing `HttpJobObservation`. Ready becomes cancelled;
running becomes cancelling; reconciling records cancellation intent; terminal
state stays unchanged. Repeating the same request is idempotent. Acknowledged
metadata does not establish physical worker stop or release slot/byte charges.
Lost delivery may follow commit, so inspect or retry the same job. Cancellation
needs no acquisition source key and starts no worker. The third generated
[service document](../../../../contracts/openapi/README.md) describes only this
explicit composition. Normal owned-state tests live in `http_job_cancellation.rs`.

## Explicit job admission

`BrowserAuth::new_with_http_job_admission` enables observation, cancellation and
`POST /api/v1/libraries/{library}/http-jobs`, advertising `http-job-admit-v1`.
The trusted host supplies `HttpJobAdmissionLimits::new(max_pending, max_bytes,
max_attempts)` and the explicit operator decision. Pending capacity is nonzero;
the byte ceiling is 1..9223372036854775807 and the attempt ceiling is 1..65535.
Existing constructors keep their previous routes and capabilities.

Use the normal cookie, exact canonical `Origin`, `X-Taviolo-Request: 1` and JSON
media type, with no query. For an owned synthetic source:

```json
{"request_key":"owned-media-1","source":"https://owned.invalid/media","max_bytes":"1048576","max_attempts":3}
```

The complete body is bounded to 8192 bytes. Fields are required and strict;
decoded source bounds use UTF-8 bytes. The exact case-sensitive request key is
1..64 ASCII letters/digits/dot/underscore/hyphen. The byte budget is a canonical
positive decimal string, preserving 64-bit precision. Requested byte and attempt
budgets must also fit the current trusted host ceilings, including on replay.
The request cannot supply identity, grants or a pending-capacity override.

The session-aware native SDK checks current session binding, expiry, credential
generation, library grant and operator decision in the same owned transaction
as intent admission. First admission returns 201 with `replayed: false`; exact
complete-input retry returns 200 with `replayed: true`, even at pending capacity.
Both use `HttpJobAdmissionReceipt` with the existing safe job projection. No
source is echoed, and admission starts no worker or source request.

Changed input for an existing key returns 409 `request_conflict`; new work at
capacity returns 429 `capacity`; shared busy admission returns 429 `busy`.
Missing sessions return 401, current scope denial 403, invalid input/host-budget
excess 400 and unavailable state 503. An explicitly uncertain native outcome
returns 503 `outcome_unknown`. Lost delivery or a 503 can follow commit: retry
the same complete request and key, preserving the native retry identity.

The fourth [service snapshot](../../../../contracts/openapi/v1-browser-http-queue-admission.json)
adds only this operation and its two DTO components. Owned in-process contracts
are in `http_job_admission.rs`; the native host tests also exercise normal
verified local TLS, cold session/intent replay, observation and cancellation.
