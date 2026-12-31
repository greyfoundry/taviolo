# Offline CLI fixture support

This directory owns shared test-only setup for offline CLI contracts.
`source_plan_fixture.rs` creates disposable local scope, source, profile,
interest, alias and interval metadata through the existing native SDK.
All names and document addresses are synthetic. The fixture starts no HTTP
owner, provider request, background service or media job.

Each caller owns its temporary directory and closes every opened store owner.
Production code must not import this fixture. Keep provider/account state,
credentials, private instructions and generated test state out of this directory.
