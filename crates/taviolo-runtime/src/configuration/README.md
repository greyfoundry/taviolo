# Runtime configuration

Owns file-based operator bootstrap settings, separate from future database/API-owned principals, grants and profile revisions.

## Strict bootstrap validation

`BootstrapConfig::from_json(&[u8])` parses one JSON object of at most 65536 bytes, including whitespace. All fields are mandatory; no defaults, environment expansion, aliases, comments, extra fields, duplicate keys or trailing documents are accepted.

An illustrative Unix document:

```json
{
  "schema_version": 1,
  "state_root": "/var/lib/taviolo",
  "max_parallelism": 4
}
```

On Windows use a native absolute path, for example `"C:\\Taviolo\\state"`. The schema version is independent of API, database and future profile versions. The root must be absolute on the current platform and contain no control characters. `max_parallelism` must be an integer from 1 through 65535; zero fails instead of selecting a default.

Validated settings have private fields and read-only accessors: `schema_version()`, `state_root()` and `max_parallelism()`. The latter returns `NonZeroU16`. It is a ceiling value for future policy enforcement, not an active scheduler or permission grant.

`ConfigError` classifies oversized input, invalid documents, unsupported versions, invalid roots and zero ceilings. Display/Debug messages and the source chain retain no supplied values or raw parser error. The settings' Debug representation redacts the root; the explicit path accessor does not. Do not log the raw input or accessor values.

## No effects or loading

Parsing does not read files, canonicalize or create directories, acquire ownership, open SQLite or start a listener. It preserves the selected path without trimming or normalizing it. A syntactically absolute path does not establish permissions, local-filesystem suitability or the trusted-directory contract required by [persistence](../persistence/README.md).

There is no configuration-file loader, environment precedence, preset/profile resolver, hot reload, secret provider or authentication bootstrap yet. A future loader must enforce `MAX_BOOTSTRAP_BYTES` while reading rather than first allocating an unbounded buffer. Reject invalid settings before performing effects; never substitute another root or an in-memory store.

## Tests

```sh
cargo test -p taviolo-runtime --test bootstrap_configuration --locked --offline
```

The ordinary suite covers exact values, strict shape/version/types, numeric and byte boundaries, duplicate/unknown keys, malformed input, path validation, redaction and absence of state effects.
