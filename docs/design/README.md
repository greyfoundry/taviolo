# Architecture

Taviolo uses one authoritative Rust backend with independently replaceable clients.

## Rust package boundaries

- `taviolo-core`: domain types, invariants, policy, authority and application operations.
- `taviolo-api`: versioned wire models and schema generation, independent of core/database types.
- `taviolo-runtime`: persistence, execution, authentication/configuration integration, HTTP mapping and external adapters.
- `taviolo`: thin server/CLI startup and composition.

Clients use the public protocol rather than the server database. Platform-specific transfer/storage lifecycle belongs to the relevant client.

## External integrations

Runtime adapters are grouped into sources, managed engines, external controllers, destinations and storage transports. They implement core capabilities and translate upstream observations into Taviolo results.

Scheduling, permissions, retention and durable application semantics remain outside adapter implementations. A connector can support several capabilities without duplicated implementations.

Application package/client directories contain README placeholders only; repository-checking tools do not imply implemented application functionality.

## Domain identities

Keep these concepts distinct:

- Logical items and their source identities/provenance.
- Asset representations and the physical locations holding their bytes.
- Job intents and individual execution attempts.
- Backend/destination handles and observed delivery receipts.
- Device desired manifests and device-confirmed local inventory.

Knowing that an external application has content is not owning a verified managed copy. Storage custody must explicitly distinguish managed, referenced and externally owned content.

## Reliability principles

- Commit durable intent before dispatching an external effect.
- Fence stale attempt observations; lease expiry is not proof an external operation stopped.
- Reconcile unknown remote outcomes before retrying potentially accepted work.
- Distinguish import acceptance, application-object observation and verified byte equality.
- Keep holds/pins, physical deletion authority and restore incarnations explicit.
- Count subscription admission in logical items, separately from asset jobs and concurrency.
- Report offline readiness from durable, verified device inventory rather than server-side transfer progress.

Profiles configure desired behaviour; current grants, operator ceilings and actual host enforcement determine what is permitted.
