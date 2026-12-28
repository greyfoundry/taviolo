# Blocking local operator composition

This directory holds focused consumers of the existing native store APIs.
The parent `owned` lifecycle retains the single authoritative `StoreOwner`
through operation completion and acknowledged shutdown.

`discovery_sources.rs` accepts bounded exact identity input and composes stable
source registration, lookup and inspection. It starts no source effects, opens
no source key and creates no alternative persistence or permission boundary.
The identity fields are trusted local operator input, not a stable wire format;
callers must keep them out of diagnostics and expose only selected metadata.
