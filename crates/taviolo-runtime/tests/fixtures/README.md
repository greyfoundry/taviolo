# Historical native-state fixtures

This directory owns synthetic, portable snapshots for migration regressions. It contains no installation data or production credentials.

`native-v10.json` was captured with the unmodified schema10 implementation at commit `a3fe4faddd401b3c5a7f2cf8916c96d4c39136a2`. It deliberately includes generated test-only key material and hex-encoded database, identity, object and staging files. Its local endpoints and content were controlled fixtures. No capture configuration, absolute paths or host logs are included.

The migration unit test validates the format, provenance, bounded size, canonical hex and exact relative-file allowlist before creating a disposable installation. It compares earlier records, ledger history and key/identity bytes across upgrade, then verifies offline content, a pending cleanup and an encrypted pending request. The old schema10 manifest refuses the upgraded store. These checks do not certify general restore, hardware power loss or network storage.

Keep historical images independent of the implementation under test. Do not regenerate this snapshot with a schema11 binary, replace migration checksums or weaken the loader to accept arbitrary paths. New historical formats need separately reviewed fixtures and tests.
