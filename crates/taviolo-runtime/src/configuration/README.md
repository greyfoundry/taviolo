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

## Bounded input loading

`BootstrapConfig::from_reader(impl Read)` reads at most 65537 bytes, including the extra byte needed to detect oversize input, then delegates to the strict parser. Short reads and interrupted I/O are handled; any other read error rejects even a complete JSON prefix. Raw I/O errors and input bytes are not kept in `ConfigLoadError` or its source chain.

`BootstrapConfig::from_file(&Path)` opens an explicit source read-only and checks regular-file metadata on that same handle before bounded reading. On Unix it opens nonblocking so a FIFO can be refused without waiting for a writer. Source symlinks/aliases follow the operator-selected file. A relative source path uses the caller's current directory; the state root remains independently absolute.

The operator must control the source and keep it stable during reading. These loaders do not certify permissions/locality, provide an atomic snapshot or bound underlying reader/filesystem latency. `ConfigLoadError` classifies read failure, nonregular opened sources and the existing safe validation errors, never raw paths or I/O details.

`from_json` itself still performs no I/O. Parsing/loading neither creates nor canonicalizes state, acquires ownership, opens SQLite nor starts a listener. It preserves the state path without trimming/normalizing it. Syntactic validity does not establish the trusted-directory contract required by [persistence](../persistence/README.md).

The [offline commands](../../../taviolo/README.md) explicitly separate validation from database preparation. There is no automatic discovery/environment precedence, preset/profile resolver, hot reload, secret provider or authentication bootstrap. Invalid input never selects another source/root or an in-memory store.

## Tests

```sh
cargo test -p taviolo-runtime --test bootstrap_configuration --locked --offline
cargo test -p taviolo-runtime --test bootstrap_loading --locked --offline
```

The ordinary suites cover strict parsing, exact values, actual read budgets, partial/interrupted/failed reads, regular-file/source-alias handling, privacy and absence of state effects. The Linux FIFO deadline fixture runs through the actual offline executable.
