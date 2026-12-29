# Historical native-state fixtures

This directory owns synthetic, portable snapshots for migration regressions. It contains no installation data or production credentials.

`native-v10.json` was captured with the unmodified schema10 implementation at commit `a3fe4faddd401b3c5a7f2cf8916c96d4c39136a2`. It deliberately includes generated test-only key material and hex-encoded database, identity, object and staging files. Its local endpoints and content were controlled fixtures. No capture configuration, absolute paths or host logs are included.

The migration unit test validates the format, provenance, bounded size, canonical hex and exact relative-file allowlist before creating a disposable installation. It compares earlier records, ledger history and key/identity bytes across upgrade, then verifies offline content, a pending cleanup and an encrypted pending request. The old schema10 manifest refuses the upgraded store. These checks do not certify general restore, hardware power loss or network storage.

Keep historical images independent of the implementation under test. Do not regenerate this snapshot with a schema11 binary, replace migration checksums or weaken the loader to accept arbitrary paths. New historical formats need separately reviewed fixtures and tests.

`native-v32.json` comes from the verified format32 product tree `95fb36c02c5e2dbf3cbb93f8e20995afc210c49a` at commit `768df5bd557861df4e96b9bda15ae1de5f2bb6ba`. The unchanged managed OPDS2 six-item acceptance case performed a real owned loopback catalog read, four original media captures, a cold native drain for the remaining two, joined every source, closed every owner and verified all six objects offline. A private test-only export then copied the closed files while holding exclusive state authority. No format33 code or dropped successor tables created this snapshot.

This snapshot deliberately includes generated synthetic key material, a complete format32 database, its empty instance lock, native content identity and six owned objects. Its loader bounds the input, checks provenance and validates an exact relative-file allowlist. The format33 regression compares all earlier table columns and rows, sequences and ledger entries after failed DDL and repeated preparation; checks original keys and objects; recovers both original run results and permanent admission charges; and verifies every object offline. The published format32 manifest refuses the upgraded store. This is a native migration regression, not installer, signing, unattended-update or platform release qualification.
