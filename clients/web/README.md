# Web client

Self-contained static, read-only download queue client for the native installation’s v1 API. Serve `index.html`, `styles.css`, `app.mjs` and `queue-client.mjs` together at the same HTTPS origin as the installation’s API. Relative asset URLs also support a nested client directory; API paths stay rooted at `/api`.

The view supports ordinary sign-in/session restoration/sign-out, explicit library selection, bounded live pages, refresh and truthful loading/empty/unavailable/failed/blocked/unknown states. Decimal strings retain identifier and byte precision. No source URL/key, principal override, pause control, progress percentage or verified offline-availability claim is introduced. Native sessions, current grants and the operator decision remain authoritative on every queue read.

There is no production Node server, external asset dependency, service worker or client credential storage. Password form input is cleared when submitted; normal browser/network copies are outside any owned-buffer guarantee. This source does not supply an installed host, static-asset server integration, TLS configuration or mobile package. Those remain separate native hosting and platform acceptance work.

Run `pnpm test` at the repository root for the client’s behavioral contracts. In this directory, install the independent pinned dev tooling with `pnpm install --frozen-lockfile --ignore-scripts`, install its managed browser with `pnpm exec playwright install chromium`, and run `pnpm test:browser`. The [owned loopback fixtures](tests/README.md) test actual rendering with synthetic API responses; they do not substitute for integrated native hosting or real-cookie enforcement.
