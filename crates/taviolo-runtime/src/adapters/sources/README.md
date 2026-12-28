# Source adapters

[The RSS2/Atom1 feed adapter](feeds/README.md) decodes bounded supplied documents into exact provider identity observations, publication metadata, enclosure choices and private source navigation. It performs no network request, persistence or admission. [The OPDS2 adapter](opds/README.md) retains bounded supplied JSON catalog observations, collection boundaries and explicit unresolved navigation. OPDS1.2, native OPDS integration and release-API integration remain reserved.

Source adapters translate source-native identities and continuation without owning subscription policy. The [native HTTP byte source](../../sources/README.md) remains separate from logical discovery and supplies the existing transport/execution authority. Durable source checkpoint/resolution and owned recurring orchestration remain integration work; no second scheduler or persistence owner is introduced.
