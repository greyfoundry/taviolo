# XML native lease transitions

`backend.rs` composes the existing pure job state machine on the caller-held SQLite connection. It validates exact owner/incarnation/generation positions, current enablement, all eight fresh XML ceilings and the shared feed/JSON/XML active ceiling. The original configuration is resolved only after metadata checks. Cancellation and uncertainty retain capacity; explicit native reconciliation is separate from a source effect.

`clock_tests.rs` uses ordinary synthetic in-process state and a fixed supplied clock to check rollback, exact expiry, nonshortening renewal and retained reservations. It starts no network effect and changes no global clock or job budget. The current ownership stage has no dispatch or successful-observation interface.
