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

## Request boundary

The configured authority must match Host/URI authority. Host comparison tolerates case and an explicit standard 443 port; conflicting/missing authorities and non-HTTPS absolute URIs deny. Query strings are rejected. Forwarded and X-real-IP headers are rejected until an explicit trusted proxy adapter exists; this router never infers scheme, identity or caller IP from them. Authorization headers belong to a future separately scoped native/device/API credential path and are rejected here.

Supplied Origin must exactly match the configured origin. Login/logout additionally require Origin and `X-Taviolo-Request: 1`. Login accepts `application/json` with optional UTF-8 charset forms, with strict unknown/duplicate fields. Simple form/text requests and cross-origin preflights deny, and no CORS permission headers are installed. Supplied fetch-site metadata accepts same-origin/none only. Header/body/origin policy precedes password work or session mutation. Cookie attributes alone are not the CSRF boundary.

Requests allow at most 32 header values/8192 name/value bytes, a 2048-byte path and 512-byte URI authority. Login bodies are limited to 8192 bytes with a five-second collection deadline; other methods require empty bodies. Ambiguous/duplicate content lengths, length/transfer-encoding conflicts and actual-length mismatches deny. The listener must separately bound parsing, network reads, connections and TLS before requests reach this router.

Eligible requests share a maintained fixed-state nonwaiting rate limiter and an immediate concurrency lease across all clones. No per-IP/user map, admission waiter queue or cleanup task is created. Cancellation releases the HTTP lease; native password workers and admitted SQL operations retain their own cleanup/ownership guarantees. Body/handler lifetime occupies the lease. Rate/concurrency rejection returns 429 with conservative retry advice. This is a global application bound, not a complete per-account/IP abuse or network-exhaustion policy.

## Cookie, secret and response handling

The cookie is `__Host-taviolo-session`, explicitly Secure/HttpOnly/SameSite Strict/Path `/`, without Domain. Expires comes from the fixed native session lifetime; restore never renews it. Duplicate/malformed auth cookies deny/clear rather than selecting ambiguous authority. Cookie parsing/building uses the maintained cookie library. Credential-bearing headers are marked sensitive for standard debug formatting; bearer values appear only at the explicit Set-Cookie transport boundary.

The independent API request wrapper owns bounded password input with redacted Debug and no ordinary serialization. Runtime moves its allocation directly into `Password`; transport/parser/library/caller copies are outside owned-buffer zeroization. Passwords/bearers are absent from response bodies, URLs, diagnostic IDs and raw error sources. Responses use no-store and nosniff. Diagnostic IDs are bounded router/process-local sequences, not credentials or global identifiers.

Wrong/unknown/disabled passwords share 401 metadata. Input/media/boundary/size/deadline/admission errors use fixed 4xx classes; state/commit/closure failures map to 503 without database/parser/hostname details. HEAD follows HTTP's empty-body rule. Current session status is an observation; protected application operations still require current scope/effect-time checks.

`browser_auth.rs` exercises actual router login/cookie replay/logout, discovery, password reset/revocation, expired persisted state, JSON/header/origin/proxy bounds and statement/deferred-commit failures. Unit fixtures use maintained fake rate clocks and Tokio paused time for clone-shared budgets, pending bodies and cancellation. These in-process checks do not certify browser enforcement or TLS hosting. TLS/listener configuration, real browser/TLS tests, trusted proxy composition, session-management UX, separately scoped device/API credentials and external-provider references remain required work.
