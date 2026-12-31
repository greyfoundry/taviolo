# Web client acceptance

The loopback fixture serves only the checked-in static client assets. Browser tests supply owned synthetic v1 API observations, then exercise actual client rendering, keyboard controls, session UI, paging and accessibility on desktop and mobile viewports.

These tests do not run against production or establish native TLS, real-cookie enforcement, installation, device availability or physical mobile-platform acceptance. Native API/session integration has separate runtime tests. Browser downloads use the exact pinned Playwright runtime without an external Chrome override.
