# API v1 models

Draft wire models for a future first public API major:

- `Capabilities`: represented API major, open capability-name list and optional local-password setup signal.
- `HttpQueuePage`, `HttpQueueEntry` and `HttpJobState`: bounded live queue observations with precise string handles/64-bit scalars, explicit lifecycle and blocked/unknown responses. No progress or execution authority is inferred.
- `HttpJobObservation`: one scoped observation using that same queue-entry vocabulary and required `api_major`/`entry` envelope. Missing or unavailable records use HTTP problems rather than invented job states.
- `catalogue::{CatalogueItemObservation, CatalogueSourceIdentityObservation, CatalogueSourceLookupObservation}`: required versioned envelopes over local IDs/linkage and registration times, with explicit optional source-specific provenance. Decimal strings preserve precision. The separate six-component `catalogue::components_schema()` document defines no routes and leaves the default document unchanged. Provider namespaces/identifiers, principal/library inventory and content availability are omitted.
- `Problem`: standard `type` member with title/status and code/request-id extensions.
- `source_configurations::SourceConfigurationObservation`: draft read-only feed/OPDS2/OPDS1.2 metadata, exact decimal-string local references/time, current-at-read flag and complete parser ceilings. Required known fields, explicit unknown future kinds and additive response compatibility preserve observation semantics. Its separate six-component document has no routes; it changes no existing default/browser document and supplies no private input or execution permission.
- `SessionLogin`: strict request with bounded owned login/password inputs and redacted Debug; decoded byte bounds precede runtime syntax/authentication checks.
- `SessionStatus`: authenticated state and optional fixed expiry, with no bearer or principal inventory.

Serde tolerates additive response fields while rejecting missing required fields and invalid representations. Login requests reject additional and duplicate fields. Semantic version/status/text validation and request authority belong to actual runtime operations. The [browser transport](../../../taviolo-runtime/src/http/README.md) consumes the session DTOs; the component schema declares no routes or stable API compatibility promise.

`discovery_profiles.rs` holds separate draft response components for exact
desired/current discovery-profile explanations, bounded response-local lineage
and per-field origins. It defines no request commands or endpoints.

`discovery_preferences.rs` adds a separate calendar-capable response document.
Cadence is an explicit whole interval or civil-calendar choice, with complete
date/time, recurrence, public zone reference, rule fingerprint and gap/fold/month
policies. Required nullable desired fields preserve inheritance; fresh calendar
availability and independent discovery bounds remain separate from intent.
Origins reuse the existing response-local lineage positions and precise string
revisions. Future cadence/policy variants remain explicitly unknown. These
models do not carry adopted rule bytes or scheduling permission. The existing
interval/default/browser documents remain unchanged; native projection and
transport acceptance are separate backend integration gates.
