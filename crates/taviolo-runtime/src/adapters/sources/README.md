# Source adapters

[The RSS2/Atom1 feed adapter](feeds/README.md) decodes bounded supplied documents into exact provider identity observations, publication metadata, enclosure choices and private source navigation. It performs no network request, persistence or admission. OPDS and release-API integrations remain reserved.

Source adapters translate source-native identities and continuation without owning subscription policy. The [native HTTP byte source](../../sources/README.md) remains separate from logical discovery and supplies the existing transport/execution authority. Durable source checkpoint/resolution and owned recurring orchestration remain integration work; no second scheduler or persistence owner is introduced.
