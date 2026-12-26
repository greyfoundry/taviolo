# Entry-point source

`main.rs` parses native OS arguments for `--help`, `check-config --config <path>` and `prepare-state --config <path>`. It delegates bounded loading/preparation to runtime, prints only safe Display diagnostics/copied observations and chooses explicit exit statuses.

No listener, raw SQL/connection handling, second settings authority or scheduler belongs here. Business policy stays in core and effects in runtime.
