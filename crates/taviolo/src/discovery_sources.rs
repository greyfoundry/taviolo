use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::NonZeroI64,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, DiscoverySourceIdentityInput, NativeContentError},
    persistence::{
        acquisitions::{DiscoverySourceId, DiscoverySourceRecord},
        local_authority::ProvisionedScope,
    },
};

pub(super) fn recognizes(command: &OsStr) -> bool {
    matches!(
        command.to_str(),
        Some("register-discovery-source" | "find-discovery-source" | "inspect-discovery-source")
    )
}
fn invalid_input() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn number(value: &OsStr) -> Result<NonZeroI64, Failure> {
    decimal::<String>(value)?
        .parse()
        .map_err(|_| invalid_input())
}
enum Operation {
    Register,
    Find,
    Inspect(DiscoverySourceId),
}
fn observed(output: &mut impl Write, record: Option<DiscoverySourceRecord>) -> Result<(), Failure> {
    match record {
        Some(record) => writeln!(
            output,
            "discovery source observed: source {}, principal {}, library {}",
            record.id.get(),
            record.principal.0,
            record.library.0
        ),
        None => writeln!(output, "discovery source observed: found false"),
    }
    .map_err(|_| Failure::Content(NativeContentError::Output))
}

pub(super) fn execute(
    arguments: &[OsString],
    output: &mut impl Write,
    input: impl Read,
    input_terminal: bool,
) -> Result<(), Failure> {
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
        principal: PrincipalId(number(principal)?.get() as u128),
        library: LibraryId(number(library)?.get() as u128),
    };
    let operation = match (command.to_str(), tail) {
        (Some("register-discovery-source"), []) => Operation::Register,
        (Some("find-discovery-source"), []) => Operation::Find,
        (Some("inspect-discovery-source"), [flag, id]) if flag == "--source" => Operation::Inspect(
            DiscoverySourceId::from_u64(number(id)?.get() as u64).map_err(|_| invalid_input())?,
        ),
        _ => return Err(Failure::Usage),
    };
    let identity = if matches!(operation, Operation::Inspect(_)) {
        None
    } else {
        if input_terminal {
            return Err(Failure::Content(NativeContentError::InputTerminal));
        }
        Some(DiscoverySourceIdentityInput::from_reader(input).map_err(Failure::Content)?)
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match operation {
        Operation::Register => {
            let receipt = native::register_discovery_source(
                &config,
                scope,
                identity.as_ref().ok_or_else(invalid_input)?,
            )
            .map_err(Failure::Content)?;
            writeln!(
                output,
                "discovery source registered: source {}, principal {}, library {}, replayed {}",
                receipt.source.id.get(),
                receipt.source.principal.0,
                receipt.source.library.0,
                receipt.replayed
            )
            .map_err(|_| Failure::Content(NativeContentError::Output))
        }
        Operation::Find => observed(
            output,
            native::find_discovery_source(
                &config,
                scope,
                identity.as_ref().ok_or_else(invalid_input)?,
            )
            .map_err(Failure::Content)?,
        ),
        Operation::Inspect(id) => {
            let record = native::inspect_discovery_source(&config, scope, id)
                .map_err(Failure::Content)?
                .ok_or(Failure::Content(NativeContentError::NotFound))?;
            observed(output, Some(record))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};

    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("metadata and invalid syntax must not consume input")
        }
    }
    fn arguments(command: &str, path: &std::path::Path, tail: &[&str]) -> Vec<OsString> {
        let mut args = vec![
            command.into(),
            "--config".into(),
            path.into(),
            "--principal".into(),
            "1".into(),
            "--library".into(),
            "1".into(),
        ];
        args.extend(tail.iter().map(OsString::from));
        args
    }
    #[test]
    fn syntax_scalar_bounds_and_terminal_refusal_precede_configuration_and_input() {
        let missing = std::path::Path::new("missing-private-source-config");
        for command in ["register-discovery-source", "find-discovery-source"] {
            let valid = arguments(command, missing, &[]);
            let mut output = Vec::new();
            let error = execute(&valid, &mut output, NoRead, true).unwrap_err();
            assert!(matches!(
                error,
                Failure::Content(NativeContentError::InputTerminal)
            ));
            assert!(output.is_empty());
            for index in [4, 6] {
                for value in ["0", "01", "-1", "1 ", "9223372036854775808"] {
                    let mut invalid = valid.clone();
                    invalid[index] = value.into();
                    let error = execute(&invalid, &mut output, NoRead, false).unwrap_err();
                    assert!(!matches!(error, Failure::Configuration(_)));
                    assert!(output.is_empty());
                }
            }
            let mut extra = valid;
            extra.push("unexpected-private-input".into());
            assert!(matches!(
                execute(&extra, &mut output, NoRead, false),
                Err(Failure::Usage)
            ));
            assert!(matches!(
                execute(
                    &arguments(command, missing, &[]),
                    &mut output,
                    br#"{"namespace":"account"}"#.as_slice(),
                    false
                ),
                Err(Failure::Content(NativeContentError::InvalidInput))
            ));
        }
        for value in ["0", "01", "-1", "9223372036854775808"] {
            let args = arguments("inspect-discovery-source", missing, &["--source", value]);
            let error = execute(&args, &mut Vec::new(), NoRead, false).unwrap_err();
            assert!(!matches!(error, Failure::Configuration(_)));
        }
        let args = arguments("inspect-discovery-source", missing, &["--source", "1"]);
        assert!(matches!(
            execute(&args, &mut Vec::new(), NoRead, true),
            Err(Failure::Configuration(_))
        ));
    }

    #[test]
    fn partial_output_failure_releases_native_owner_and_exact_retry_recovers_original() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("source-output-fixture").unwrap(),
        )
        .unwrap();
        let path = directory.path().join("operator.json");
        std::fs::write(
            &path,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":1}),
            )
            .unwrap(),
        )
        .unwrap();
        let config = BootstrapConfig::from_file(&path).unwrap();
        native::set_download_grant(&config, scope, true).unwrap();
        let body = br#"{"namespace":"private-account","identifier":"private-stable-identity"}"#;
        let mut args = arguments("register-discovery-source", &path, &[]);
        args[4] = scope.principal.0.to_string().into();
        args[6] = scope.library.0.to_string().into();
        struct PartialOutput {
            prefix: Vec<u8>,
        }
        impl Write for PartialOutput {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let count = bytes.len().min(5 - self.prefix.len());
                if count == 0 {
                    return Err(std::io::Error::other("synthetic private output error"));
                }
                self.prefix.extend_from_slice(&bytes[..count]);
                Ok(count)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut failed = PartialOutput { prefix: Vec::new() };
        assert!(matches!(
            execute(&args, &mut failed, body.as_slice(), false),
            Err(Failure::Content(NativeContentError::Output))
        ));
        assert_eq!(failed.prefix, b"disco");
        let input = DiscoverySourceIdentityInput::from_reader(body.as_slice()).unwrap();
        let original = native::find_discovery_source(&config, scope, &input)
            .unwrap()
            .unwrap();
        assert_eq!(original.id.get(), 1);
        let mut output = Vec::new();
        execute(&args, &mut output, body.as_slice(), false)
            .unwrap_or_else(|_| panic!("exact retry"));
        assert_eq!(
            String::from_utf8(output).unwrap(),
            format!(
                "discovery source registered: source 1, principal {}, library {}, replayed true\n",
                scope.principal.0, scope.library.0
            )
        );
        args[0] = "inspect-discovery-source".into();
        args.extend([OsString::from("--source"), OsString::from("1")]);
        execute(&args, &mut Vec::new(), NoRead, false)
            .unwrap_or_else(|_| panic!("keyless metadata inspection"));
        assert!(!root.join("acquisition.key").exists());
    }
}
