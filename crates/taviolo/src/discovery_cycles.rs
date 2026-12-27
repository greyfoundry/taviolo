use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::{NonZeroI64, NonZeroU16, NonZeroU32},
    path::PathBuf,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, NativeContentError},
    persistence::{
        acquisitions::{
            AcquisitionError, AcquisitionKey, DiscoveryCycleId, DiscoveryCycleKey,
            DiscoveryCycleRecord, DiscoveryHttpItem, DiscoveryItemKey, HttpAcquisitionRequest,
            JobState, SourceUri,
        },
        local_authority::ProvisionedScope,
        store::RequestError,
    },
};

pub(super) fn recognizes(command: &OsStr) -> bool {
    matches!(
        command.to_str(),
        Some(
            "open-discovery-cycle"
                | "inspect-discovery-cycle"
                | "close-discovery-cycle"
                | "admit-cycle-http"
        )
    )
}
fn input_error() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn request_error(error: AcquisitionError) -> Failure {
    Failure::Content(NativeContentError::Request(RequestError::Operation(error)))
}
fn number<T: std::str::FromStr>(value: &OsStr) -> Result<T, Failure> {
    // Reuse the shared canonical grammar, then validate the typed range before IO.
    decimal::<String>(value)?.parse().map_err(|_| input_error())
}
fn text(value: &OsStr) -> Result<&str, Failure> {
    value.to_str().ok_or_else(input_error)
}
fn id(value: &OsStr) -> Result<DiscoveryCycleId, Failure> {
    DiscoveryCycleId::from_u64(number::<NonZeroI64>(value)?.get() as u64).map_err(request_error)
}
enum Operation {
    Open {
        key: DiscoveryCycleKey,
        limit: NonZeroU32,
    },
    Inspect(DiscoveryCycleId),
    Close(DiscoveryCycleId),
    Admit {
        cycle: DiscoveryCycleId,
        item: DiscoveryItemKey,
        key: AcquisitionKey,
        bytes: NonZeroI64,
        attempts: NonZeroU16,
        pending: NonZeroU32,
    },
}
fn parse(arguments: &[OsString]) -> Result<(PathBuf, ProvisionedScope, Operation), Failure> {
    let [
        command,
        config_flag,
        path,
        principal_flag,
        principal,
        library_flag,
        library,
        tail @ ..,
    ] = arguments
    else {
        return Err(Failure::Usage);
    };
    if config_flag != "--config" || principal_flag != "--principal" || library_flag != "--library" {
        return Err(Failure::Usage);
    }
    let scope = ProvisionedScope {
        principal: PrincipalId(number::<NonZeroI64>(principal)?.get() as u128),
        library: LibraryId(number::<NonZeroI64>(library)?.get() as u128),
    };
    let operation = match command.to_str() {
        Some("open-discovery-cycle") => {
            let [key_flag, key, limit_flag, limit] = tail else {
                return Err(Failure::Usage);
            };
            if key_flag != "--cycle-key" || limit_flag != "--item-limit" {
                return Err(Failure::Usage);
            }
            Operation::Open {
                key: DiscoveryCycleKey::parse(text(key)?).map_err(request_error)?,
                limit: number(limit)?,
            }
        }
        Some("inspect-discovery-cycle" | "close-discovery-cycle") => {
            let [flag, value] = tail else {
                return Err(Failure::Usage);
            };
            if flag != "--cycle" {
                return Err(Failure::Usage);
            }
            if command == "inspect-discovery-cycle" {
                Operation::Inspect(id(value)?)
            } else {
                Operation::Close(id(value)?)
            }
        }
        Some("admit-cycle-http") => {
            let [
                cycle_flag,
                cycle,
                item_flag,
                item,
                key_flag,
                key,
                bytes_flag,
                bytes,
                attempts_flag,
                attempts,
                pending_flag,
                pending,
            ] = tail
            else {
                return Err(Failure::Usage);
            };
            if cycle_flag != "--cycle"
                || item_flag != "--item-key"
                || key_flag != "--request-key"
                || bytes_flag != "--max-bytes"
                || attempts_flag != "--max-attempts"
                || pending_flag != "--max-pending"
            {
                return Err(Failure::Usage);
            }
            Operation::Admit {
                cycle: id(cycle)?,
                item: DiscoveryItemKey::parse(text(item)?).map_err(request_error)?,
                key: AcquisitionKey::parse(text(key)?).map_err(request_error)?,
                bytes: number(bytes)?,
                attempts: number(attempts)?,
                pending: number(pending)?,
            }
        }
        _ => return Err(Failure::Usage),
    };
    Ok((PathBuf::from(path), scope, operation))
}
fn cycle_line(
    output: &mut impl Write,
    verb: &str,
    cycle: DiscoveryCycleRecord,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    let suffix = replayed.map_or_else(String::new, |value| format!(", replayed {value}"));
    writeln!(
        output,
        "discovery cycle {verb}: cycle {}, limit {}, admitted {}, closed {}{suffix}",
        cycle.id.get(),
        cycle.item_limit,
        cycle.admitted,
        cycle.closed
    )
    .map_err(|_| Failure::Content(NativeContentError::Output))
}
fn state_name(state: JobState) -> &'static str {
    match state {
        JobState::Ready { .. } => "ready",
        JobState::Running => "running",
        JobState::Cancelling => "cancelling",
        JobState::Reconciling { .. } => "reconciling",
        JobState::Completed => "completed",
        JobState::Cancelled => "cancelled",
        JobState::Failed => "failed",
    }
}

pub(super) fn execute(
    arguments: &[OsString],
    output: &mut impl Write,
    input: impl Read,
    input_terminal: bool,
) -> Result<(), Failure> {
    let (path, scope, operation) = parse(arguments)?;
    if matches!(&operation, Operation::Admit { .. }) && input_terminal {
        return Err(Failure::Content(NativeContentError::InputTerminal));
    }
    let config = BootstrapConfig::from_file(&path).map_err(Failure::Configuration)?;
    match operation {
        Operation::Open { key, limit } => {
            let result = native::open_discovery_cycle(&config, scope, &key, limit)
                .map_err(Failure::Content)?;
            cycle_line(output, "opened", result.cycle, Some(result.replayed))
        }
        Operation::Inspect(id) => {
            let cycle = native::inspect_discovery_cycle(&config, scope, id)
                .map_err(Failure::Content)?
                .ok_or_else(|| request_error(AcquisitionError::CycleNotFound))?;
            cycle_line(output, "observed", cycle, None)
        }
        Operation::Close(id) => {
            let cycle =
                native::close_discovery_cycle(&config, scope, id).map_err(Failure::Content)?;
            cycle_line(output, "closed", cycle, None)
        }
        Operation::Admit {
            cycle,
            item,
            key,
            bytes,
            attempts,
            pending,
        } => {
            let source = SourceUri::from_reader(input).map_err(request_error)?;
            let request =
                HttpAcquisitionRequest::new(source, bytes.get() as u64, u32::from(attempts.get()))
                    .map_err(request_error)?;
            let receipt = native::admit_discovery_http_item(
                &config,
                scope,
                DiscoveryHttpItem {
                    cycle,
                    item_key: item,
                    request_key: key,
                    request,
                },
                pending,
            )
            .map_err(Failure::Content)?;
            writeln!(
                output,
                "cycle item: cycle {}, ordinal {}, job {}, admitted {}, state {}, replayed {}",
                receipt.cycle.id.get(),
                receipt.ordinal,
                receipt.record.id.get(),
                receipt.cycle.admitted,
                state_name(receipt.record.snapshot.state),
                receipt.replayed
            )
            .map_err(|_| Failure::Content(NativeContentError::Output))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taviolo_runtime::persistence::{
        StateAuthority,
        local_authority::{ProvisioningKey, provision_local_scope},
    };

    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("invalid/non-admission command must not read source input")
        }
    }
    fn args(
        command: &str,
        path: &std::path::Path,
        scope: ProvisionedScope,
        tail: &[&str],
    ) -> Vec<OsString> {
        let mut result = vec![
            command.into(),
            "--config".into(),
            path.into(),
            "--principal".into(),
            scope.principal.0.to_string().into(),
            "--library".into(),
            scope.library.0.to_string().into(),
        ];
        result.extend(tail.iter().map(OsString::from));
        result
    }
    #[test]
    fn grammar_and_typed_bounds_precede_configuration_and_source_input() {
        let path = std::path::Path::new("missing-cycle-config.json");
        let scope = ProvisionedScope {
            principal: PrincipalId(1),
            library: LibraryId(1),
        };
        let valid = [
            "--cycle",
            "1",
            "--item-key",
            "item",
            "--request-key",
            "request",
            "--max-bytes",
            "100",
            "--max-attempts",
            "2",
            "--max-pending",
            "4",
        ];
        for (index, value) in [
            (1, "0"),
            (1, "9223372036854775808"),
            (3, "invalid key"),
            (5, "invalid key"),
            (7, "0"),
            (7, "9223372036854775808"),
            (9, "0"),
            (9, "65536"),
            (11, "0"),
            (11, "4294967296"),
        ] {
            let mut tail = valid;
            tail[index] = value;
            let arguments = args("admit-cycle-http", path, scope, &tail);
            let mut output = Vec::new();
            assert!(matches!(
                execute(&arguments, &mut output, NoRead, false),
                Err(Failure::Content(_))
            ));
            assert!(output.is_empty());
        }
        for value in ["01", "+1", " 1"] {
            let mut tail = valid;
            tail[1] = value;
            assert!(matches!(
                execute(
                    &args("admit-cycle-http", path, scope, &tail),
                    &mut Vec::new(),
                    NoRead,
                    false
                ),
                Err(Failure::Usage)
            ));
        }
        let mut flags = valid;
        flags[0] = "--unknown";
        assert!(matches!(
            execute(
                &args("admit-cycle-http", path, scope, &flags),
                &mut Vec::new(),
                NoRead,
                false
            ),
            Err(Failure::Usage)
        ));
        assert!(matches!(
            execute(
                &args("admit-cycle-http", path, scope, &valid),
                &mut Vec::new(),
                NoRead,
                true
            ),
            Err(Failure::Content(NativeContentError::InputTerminal))
        ));
        assert!(matches!(
            execute(
                &args(
                    "open-discovery-cycle",
                    path,
                    scope,
                    &["--cycle-key", "key", "--item-limit", "0"]
                ),
                &mut Vec::new(),
                NoRead,
                false
            ),
            Err(Failure::Content(_))
        ));
    }

    #[test]
    fn committed_output_loss_recovers_same_cycle_and_item_after_acknowledged_release() {
        struct RejectAfterRelease<'a>(&'a std::path::Path);
        impl Write for RejectAfterRelease<'_> {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                let guard = StateAuthority::try_acquire(self.0)
                    .expect("output must follow acknowledged root release");
                drop(guard);
                Err(std::io::Error::other("synthetic cycle output failure"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("cycle-output").unwrap()).unwrap();
        let path = directory.path().join("operator.json");
        std::fs::write(
            &path,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":2}),
            )
            .unwrap(),
        )
        .unwrap();
        let config = BootstrapConfig::from_file(&path).unwrap();
        native::set_download_grant(&config, scope, true).unwrap();
        let open = args(
            "open-discovery-cycle",
            &path,
            scope,
            &["--cycle-key", "private-key", "--item-limit", "1"],
        );
        assert!(matches!(
            execute(&open, &mut RejectAfterRelease(&root), NoRead, false),
            Err(Failure::Content(NativeContentError::Output))
        ));
        let mut output = Vec::new();
        assert!(execute(&open, &mut output, NoRead, false).is_ok());
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "discovery cycle opened: cycle 1, limit 1, admitted 0, closed false, replayed true\n"
        );
        let admit = args(
            "admit-cycle-http",
            &path,
            scope,
            &[
                "--cycle",
                "1",
                "--item-key",
                "private-item",
                "--request-key",
                "private-request",
                "--max-bytes",
                "100",
                "--max-attempts",
                "2",
                "--max-pending",
                "1",
            ],
        );
        let source = b"https://fixture.invalid/private?token=CYCLE-UNIT-FIXTURE";
        assert!(matches!(
            execute(
                &admit,
                &mut RejectAfterRelease(&root),
                std::io::Cursor::new(source),
                false
            ),
            Err(Failure::Content(NativeContentError::Output))
        ));
        assert!(
            execute(
                &args("close-discovery-cycle", &path, scope, &["--cycle", "1"]),
                &mut Vec::new(),
                NoRead,
                false
            )
            .is_ok()
        );
        let mut output = Vec::new();
        assert!(execute(&admit, &mut output, std::io::Cursor::new(source), false).is_ok());
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "cycle item: cycle 1, ordinal 1, job 1, admitted 1, state ready, replayed true\n"
        );
    }
}
