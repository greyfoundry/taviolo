# Entry-point tests

`offline_commands.rs` invokes the actual built binary over parent-owned temporary configuration/state. Eleven portable cases verify help/grammar/exits, noncreating validation, real repeated preparation, owned-root contention, fail-before-database validation, byte bounds, safe output and native Unicode source paths.

Additional Unix cases use a non-UTF8 filename and an explicit source symlink. The Linux FIFO fixture uses the system `mkfifo` utility and requires refusal without waiting for a writer. It is an ordinary failing-on-error case, not a setup-dependent successful skip.

`local_authority_commands.rs` adds nine portable actual-binary cases for help/grammar, keyed identity reuse, distinct scopes, owned/missing roots, fail-before-state validation, native/relative config paths, safe errors and retained ownership through failed open/process exit. Each OS also rejects a native non-text key without lossy conversion: non-UTF8 on Unix, unpaired UTF-16 on Windows.

`local_profile_commands.rs` adds ten portable actual-binary cases for immutable retry after later edits/restart, library/key-case selection, conflicts/exact missing selections, current configuration ceilings and explicit replacement, grammar/ranges/keys before effects, owned/missing/unprepared roots, native relative Unicode config and real failed-open retained ownership through process exit. An additional case on each OS rejects native non-text profile keys and numeric arguments without lossy conversion.

Children have a 20-second parent deadline with kill/reap cleanup on failure. They receive no stdin and emit only bounded command output. Three adjacent binary unit tests inject rejected output and require a fixed error instead of a panic; lost provisioning output must recover the same IDs, and lost profile output must recover the original revision even after a later edit.

```sh
cargo test -p taviolo --locked --offline
```

The existing runtime OS matrix also runs this complete package on Linux/Windows. These are offline composition checks, not service/authentication, host-isolation, installation or power-loss support certification.
