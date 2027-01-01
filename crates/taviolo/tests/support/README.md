# Offline CLI fixture support

This directory owns shared test-only setup for offline CLI contracts.
`source_plan_fixture.rs` creates disposable local scope, source, profile,
interest, alias and interval metadata through the existing native SDK.
All names and document addresses are synthetic. The fixture starts no HTTP
owner, provider request, background service or media job.

Each caller owns its temporary directory and closes every opened store owner.
Production code must not import this fixture. Keep provider/account state,
credentials, private instructions and generated test state out of this directory.

`source_run_producer.rs` configures the owned source-run producer's accepted
socket for blocking I/O before applying the existing two-second read/write
timeouts. The accept loop stays nonblocking for bounded stop and positive join.
Its normal delayed-request regression explicitly represents Windows' inherited
nonblocking socket mode on every platform, joins its owned client before any
failure assertion, and preserves both timeout and exact-byte checks.
