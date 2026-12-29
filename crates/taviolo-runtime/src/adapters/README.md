# External adapters

The compiled [source category](sources/README.md) implements bounded RSS2/Atom1 feed, OPDS2 JSON catalog and OPDS 1.2 Atom XML observations. `engines`, `controllers`, `destinations` and `storage` remain reserved integration categories.

Adapters implement core capabilities and normalise external observations/receipts. Scheduling, permissions and retention stay outside adapters. A connector can share one implementation across multiple capabilities.
