# Security and authority

Owns principal/library/device/backend scope, supported actions, grants and pure authorisation rules.

`is_allowed` currently requires one exact principal/library/action grant and an operator permission. Missing, unrelated or partial grants deny access; operator denial always wins.

The caller must supply trusted, already-resolved identities and grants. This does not implement authentication, grant persistence/revocation, roles or a complete application authorisation boundary. Credential storage and authentication transport remain runtime concerns.
