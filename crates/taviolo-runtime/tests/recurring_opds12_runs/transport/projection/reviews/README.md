# Reviewed original XML contracts

This directory owns native transaction and actual transfer acceptance for explicit original XML identity decisions. The [parent contracts](../reviews.rs) cover complete entry positions, source provenance, current grants, keyless metadata and unchanged original fields.

[native.rs](native.rs) checks refused and ignored writes, real deferred commit failure, projection rollback and immutable retained decisions. [transfer.rs](transfer.rs) sends an explicitly reviewed original link through the existing HTTP owner, closes the source and store, then verifies the actual offline bytes and cold replay. Fixtures are owned or synthetic and use no production data or endpoints.
