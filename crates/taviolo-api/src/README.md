# API source

Versioned transport models and schema exports, independent of core and runtime implementation.

`v1` contains draft request and response DTOs. `components_schema` exports their
OpenAPI components without operations. The separate `browser_service_schema`
describes the explicit implemented native browser compositions, reusing those
components; its reviewed artifacts live in the [contract directory](../../../contracts/openapi/README.md).

Actual routing, sessions and current authority belong to the
[runtime browser mapping](../../taviolo-runtime/src/http/README.md). This crate
opens no state or listener and supplies no caller permission. The descriptions
remain a draft subset, with no complete stable public API or SDK compatibility
guarantee.
