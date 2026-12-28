# Blocking local operator composition

This directory holds focused consumers of the existing native store APIs.
The parent `owned` lifecycle retains the single authoritative `StoreOwner`
through operation completion and acknowledged shutdown.

`discovery_sources.rs` accepts bounded exact identity input and composes stable
source registration, lookup and inspection. It starts no source effects, opens
no source key and creates no alternative persistence or permission boundary.
The identity fields are trusted local operator input, not a stable wire format;
callers must keep them out of diagnostics and expose only selected metadata.

`discovery_aliases.rs` consumes the existing exact alias revision, current lookup
and historical inspection APIs. Identity and alias name types remain distinct.
Both input DTOs use the parent's private `read_operator_document` loader, which
retains the 8193rd-byte sentinel before the 8192-byte document bound is accepted.
Typed SDK operations own target scope, current grants, CAS and immutable history;
operator consumers add no alias policy, implicit registration or effect routing.

`discovery_cycle_sources.rs` exposes immutable cycle-source binding and inspection through the same owner and current SDK grants. Its typed input carries an existing source and optional exact historical alias reference, never a name to resolve. Metadata replay preserves original binding after later work or alias changes, without opening a key or changing admission/interval state. Both CLI consumers read no stdin.
