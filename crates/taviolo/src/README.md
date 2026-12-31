# Entry-point source

`main.rs` parses native OS arguments for help, `check-config`, `prepare-state` and `provision-local-scope --config <path> --request-key <key>`. It delegates loading/preparation/provisioning to runtime, prints only safe Display diagnostics/copied observations and chooses explicit exit statuses. Configuration paths remain native; retry keys must be supported ASCII without lossy conversion.

`revise-local-profile` and `explain-local-profile` add explicit library/key/revision selection and canonical decimal arguments. Runtime owns immutable history and current-ceiling policy; explanation obtains that ceiling from the current validated configuration. Values/keys are validated before loading where possible. Output rejection after commit must retry the same target and contents. These commands add no direct core/SQLx dependency or remote authority boundary.

No listener, raw SQL/connection handling, second settings authority or scheduler belongs here. Business policy stays in core and effects in runtime.

`content.rs` adds explicit download grant/revoke, one-target private-input fetch, inspection, offline verify/read and bounded prior-run streaming recovery. It retains native paths/canonical numbers, rejects terminal URL/binary flows as applicable and delegates ownership, claims, signals, I/O and recovery to runtime. Fetch does not select unrelated jobs or implicitly grant authority. See the [command guide](../README.md).

`list-http-json-v1` takes the same explicit config, scope, `--after-job` and
`--limit` as `list-http`, returning one draft v1 JSON queue page and a newline.
The original text command is unchanged. Listing is read-only and acknowledges
owner closure before output. Error diagnostics stay on stderr with nonzero exit;
there is no success-shaped empty page on permission or ownership failure. See
API queue components for exact string scalars and live-pagination semantics.

`browser_schema.rs` handles only `export-browser-schema-v1` with one explicit
`--composition session|http-queue`. It delegates generation to the state-free
native SDK, writes and flushes the complete document, and maps output failures to
the existing fixed diagnostic. It consumes no config/stdin, creates no owner or
listener and changes no other command's routing or policy.
