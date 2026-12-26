# Entry-point source

`main.rs` parses native OS arguments for help, `check-config`, `prepare-state` and `provision-local-scope --config <path> --request-key <key>`. It delegates loading/preparation/provisioning to runtime, prints only safe Display diagnostics/copied observations and chooses explicit exit statuses. Configuration paths remain native; retry keys must be supported ASCII without lossy conversion.

No listener, raw SQL/connection handling, second settings authority or scheduler belongs here. Business policy stays in core and effects in runtime.
