use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::{NonZeroI64, NonZeroU64},
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, DiscoverySourceAliasNameInput, NativeContentError},
    persistence::{
        acquisitions::{
            DiscoverySourceAliasId, DiscoverySourceAliasRecord, DiscoverySourceAliasRef,
            DiscoverySourceId,
        },
        local_authority::ProvisionedScope,
    },
};

pub(super) fn recognizes(command: &OsStr) -> bool {
    matches!(
        command.to_str(),
        Some(
            "revise-discovery-source-alias"
                | "resolve-discovery-source-alias"
                | "inspect-discovery-source-alias"
        )
    )
}
fn invalid() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn number<T: std::str::FromStr>(value: &OsStr) -> Result<T, Failure> {
    decimal::<String>(value)?.parse().map_err(|_| invalid())
}
enum Operation {
    Revise {
        expected: u64,
        target: Option<DiscoverySourceId>,
        observed: i64,
    },
    Resolve,
    Inspect(DiscoverySourceAliasRef),
}
fn line(
    output: &mut impl Write,
    record: DiscoverySourceAliasRecord,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    let verb = if replayed.is_some() {
        "saved"
    } else {
        "observed"
    };
    let target = record
        .target
        .map_or_else(|| "none".to_owned(), |id| id.get().to_string());
    let suffix = replayed.map_or_else(String::new, |value| format!(", replayed {value}"));
    writeln!(output, "discovery alias {verb}: alias {}, revision {}, target {target}, observed-at {}, current {}{suffix}",
        record.reference.alias.get(), record.reference.revision, record.observed_at, record.current)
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
        principal: PrincipalId(number::<NonZeroI64>(principal)?.get() as u128),
        library: LibraryId(number::<NonZeroI64>(library)?.get() as u128),
    };
    let operation = match command.to_str() {
        Some("revise-discovery-source-alias") => {
            let [
                expected_flag,
                expected,
                target_flag,
                target,
                observed_flag,
                observed,
            ] = tail
            else {
                return Err(Failure::Usage);
            };
            if expected_flag != "--expected-revision"
                || target_flag != "--target-source"
                || observed_flag != "--observed-at"
            {
                return Err(Failure::Usage);
            }
            let expected: u64 = number(expected)?;
            if expected >= i64::MAX as u64 {
                return Err(invalid());
            }
            let observed: i64 = number(observed)?;
            let target = if target == "none" {
                None
            } else {
                Some(
                    DiscoverySourceId::from_u64(number::<NonZeroI64>(target)?.get() as u64)
                        .map_err(|_| invalid())?,
                )
            };
            Operation::Revise {
                expected,
                target,
                observed,
            }
        }
        Some("resolve-discovery-source-alias") if tail.is_empty() => Operation::Resolve,
        Some("inspect-discovery-source-alias") => {
            let [alias_flag, alias, revision_flag, revision] = tail else {
                return Err(Failure::Usage);
            };
            if alias_flag != "--alias" || revision_flag != "--revision" {
                return Err(Failure::Usage);
            }
            Operation::Inspect(DiscoverySourceAliasRef {
                alias: DiscoverySourceAliasId::from_u64(number::<NonZeroI64>(alias)?.get() as u64)
                    .map_err(|_| invalid())?,
                revision: NonZeroU64::new(number::<NonZeroI64>(revision)?.get() as u64)
                    .ok_or_else(invalid)?,
            })
        }
        _ => return Err(Failure::Usage),
    };
    let name = if matches!(operation, Operation::Inspect(_)) {
        None
    } else {
        if input_terminal {
            return Err(Failure::Content(NativeContentError::InputTerminal));
        }
        Some(DiscoverySourceAliasNameInput::from_reader(input).map_err(Failure::Content)?)
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match operation {
        Operation::Revise {
            expected,
            target,
            observed,
        } => {
            let saved = native::revise_discovery_source_alias(
                &config,
                scope,
                name.as_ref().ok_or_else(invalid)?,
                expected,
                target,
                observed,
            )
            .map_err(Failure::Content)?;
            line(output, saved.alias, Some(saved.replayed))
        }
        Operation::Resolve => match native::resolve_discovery_source_alias(
            &config,
            scope,
            name.as_ref().ok_or_else(invalid)?,
        )
        .map_err(Failure::Content)?
        {
            Some(record) => line(output, record, None),
            None => writeln!(output, "discovery alias observed: found false")
                .map_err(|_| Failure::Content(NativeContentError::Output)),
        },
        Operation::Inspect(reference) => {
            let record = native::inspect_discovery_source_alias(&config, scope, reference)
                .map_err(Failure::Content)?
                .ok_or(Failure::Content(NativeContentError::NotFound))?;
            line(output, record, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taviolo_runtime::execution::native::DiscoverySourceIdentityInput;
    use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};

    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("alias metadata and invalid syntax must not consume input")
        }
    }
    fn args(command: &str, path: &std::path::Path, tail: &[&str]) -> Vec<OsString> {
        let mut result = vec![
            command.into(),
            "--config".into(),
            path.into(),
            "--principal".into(),
            "1".into(),
            "--library".into(),
            "1".into(),
        ];
        result.extend(tail.iter().map(OsString::from));
        result
    }
    #[test]
    fn alias_scalar_terminal_and_document_failures_precede_configuration_or_reads() {
        let missing = std::path::Path::new("missing-private-alias-configuration");
        let tail = [
            "--expected-revision",
            "0",
            "--target-source",
            "none",
            "--observed-at",
            "0",
        ];
        for (command, tail) in [
            ("revise-discovery-source-alias", &tail[..]),
            ("resolve-discovery-source-alias", &[][..]),
        ] {
            let valid = args(command, missing, tail);
            let error = execute(&valid, &mut Vec::new(), NoRead, true).unwrap_err();
            assert!(matches!(
                error,
                Failure::Content(NativeContentError::InputTerminal)
            ));
            for index in [4, 6] {
                for value in ["0", "01", "-1", "9223372036854775808"] {
                    let mut invalid = valid.clone();
                    invalid[index] = value.into();
                    let error = execute(&invalid, &mut Vec::new(), NoRead, false).unwrap_err();
                    assert!(!matches!(error, Failure::Configuration(_)));
                }
            }
            assert!(matches!(
                execute(
                    &valid,
                    &mut Vec::new(),
                    br#"{"namespace":"account"}"#.as_slice(),
                    false
                ),
                Err(Failure::Content(NativeContentError::InvalidInput))
            ));
        }
        let valid = args("revise-discovery-source-alias", missing, &tail);
        for (index, values) in [
            (8, &["01", "-1", "9223372036854775807"][..]),
            (10, &["0", "01", "-1", "NONE", "9223372036854775808"][..]),
            (12, &["-1", "+1", "01", "9223372036854775808"][..]),
        ] {
            for value in values {
                let mut invalid = valid.clone();
                invalid[index] = (*value).into();
                let error = execute(&invalid, &mut Vec::new(), NoRead, false).unwrap_err();
                assert!(!matches!(error, Failure::Configuration(_)));
            }
        }
        for (alias, revision) in [
            ("0", "1"),
            ("1", "0"),
            ("01", "1"),
            ("1", "01"),
            ("1", "9223372036854775808"),
        ] {
            let invalid = args(
                "inspect-discovery-source-alias",
                missing,
                &["--alias", alias, "--revision", revision],
            );
            let error = execute(&invalid, &mut Vec::new(), NoRead, false).unwrap_err();
            assert!(!matches!(error, Failure::Configuration(_)));
        }
        let valid = args(
            "inspect-discovery-source-alias",
            missing,
            &["--alias", "1", "--revision", "1"],
        );
        assert!(matches!(
            execute(&valid, &mut Vec::new(), NoRead, true),
            Err(Failure::Configuration(_))
        ));
    }

    #[test]
    fn lost_alias_output_recovers_original_receipt_after_later_head_and_native_close() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("alias-output-fixture").unwrap(),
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
        let identity = DiscoverySourceIdentityInput::from_reader(
            br#"{"namespace":"fixture-account","identifier":"source-A"}"#.as_slice(),
        )
        .unwrap();
        native::register_discovery_source(&config, scope, &identity).unwrap();
        let body = br#"{"namespace":"fixture-account","alias":"private-mutable-name"}"#;
        let mut arguments = args(
            "revise-discovery-source-alias",
            &path,
            &[
                "--expected-revision",
                "0",
                "--target-source",
                "1",
                "--observed-at",
                "100",
            ],
        );
        arguments[4] = scope.principal.0.to_string().into();
        arguments[6] = scope.library.0.to_string().into();
        struct PartialOutput(Vec<u8>);
        impl Write for PartialOutput {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let count = bytes.len().min(5 - self.0.len());
                if count == 0 {
                    return Err(std::io::Error::other(
                        "synthetic private alias output error",
                    ));
                }
                self.0.extend_from_slice(&bytes[..count]);
                Ok(count)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut failed = PartialOutput(Vec::new());
        assert!(matches!(
            execute(&arguments, &mut failed, body.as_slice(), false),
            Err(Failure::Content(NativeContentError::Output))
        ));
        assert_eq!(failed.0, b"disco");
        let name = DiscoverySourceAliasNameInput::from_reader(body.as_slice()).unwrap();
        let original = native::resolve_discovery_source_alias(&config, scope, &name)
            .unwrap()
            .unwrap();
        assert_eq!(original.reference.revision.get(), 1);
        native::revise_discovery_source_alias(&config, scope, &name, 1, None, 200).unwrap();
        let mut output = Vec::new();
        execute(&arguments, &mut output, body.as_slice(), false)
            .unwrap_or_else(|_| panic!("original alias retry"));
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "discovery alias saved: alias 1, revision 1, target 1, observed-at 100, current false, replayed true\n"
        );
        let mut inspect = args(
            "inspect-discovery-source-alias",
            &path,
            &["--alias", "1", "--revision", "1"],
        );
        inspect[4] = scope.principal.0.to_string().into();
        inspect[6] = scope.library.0.to_string().into();
        execute(&inspect, &mut Vec::new(), NoRead, false)
            .unwrap_or_else(|_| panic!("exact alias metadata"));
        assert!(!root.join("acquisition.key").exists());
    }
}
