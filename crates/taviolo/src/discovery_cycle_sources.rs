use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::{NonZeroI64, NonZeroU64},
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, NativeContentError},
    persistence::{
        acquisitions::{
            DiscoveryCycleId, DiscoveryCycleSourceInput, DiscoveryCycleSourceRecord,
            DiscoverySourceAliasId, DiscoverySourceAliasRef, DiscoverySourceId,
        },
        local_authority::ProvisionedScope,
    },
};

pub(super) fn recognizes(command: &OsStr) -> bool {
    matches!(
        command.to_str(),
        Some("bind-discovery-cycle-source" | "inspect-discovery-cycle-source")
    )
}
fn invalid() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn number(value: &OsStr) -> Result<NonZeroI64, Failure> {
    decimal::<String>(value)?.parse().map_err(|_| invalid())
}
enum Operation {
    Bind(DiscoveryCycleSourceInput),
    Inspect(DiscoveryCycleId),
}
fn line(
    output: &mut impl Write,
    record: DiscoveryCycleSourceRecord,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    let verb = if replayed.is_some() {
        "saved"
    } else {
        "observed"
    };
    let alias = record.alias.map_or_else(
        || "none, alias-revision none".to_owned(),
        |r| format!("{}, alias-revision {}", r.alias.get(), r.revision),
    );
    let suffix = replayed.map_or_else(String::new, |v| format!(", replayed {v}"));
    writeln!(
        output,
        "discovery cycle source {verb}: cycle {}, source {}, alias {alias}, bound-at {}{suffix}",
        record.cycle.get(),
        record.source.get(),
        record.bound_at
    )
    .map_err(|_| Failure::Content(NativeContentError::Output))
}
pub(super) fn execute(
    arguments: &[OsString],
    output: &mut impl Write,
    _input: impl Read,
    _input_terminal: bool,
) -> Result<(), Failure> {
    let [
        command,
        config_flag,
        path,
        principal_flag,
        principal,
        library_flag,
        library,
        cycle_flag,
        cycle,
        tail @ ..,
    ] = arguments
    else {
        return Err(Failure::Usage);
    };
    if config_flag != "--config"
        || principal_flag != "--principal"
        || library_flag != "--library"
        || cycle_flag != "--cycle"
    {
        return Err(Failure::Usage);
    }
    let scope = ProvisionedScope {
        principal: PrincipalId(number(principal)?.get() as u128),
        library: LibraryId(number(library)?.get() as u128),
    };
    let cycle = DiscoveryCycleId::from_u64(number(cycle)?.get() as u64).map_err(|_| invalid())?;
    let operation = match command.to_str() {
        Some("inspect-discovery-cycle-source") if tail.is_empty() => Operation::Inspect(cycle),
        Some("bind-discovery-cycle-source") => {
            let [source_flag, source, rest @ ..] = tail else {
                return Err(Failure::Usage);
            };
            if source_flag != "--source" {
                return Err(Failure::Usage);
            }
            let source =
                DiscoverySourceId::from_u64(number(source)?.get() as u64).map_err(|_| invalid())?;
            let alias = match rest {
                [] => None,
                [alias_flag, alias, revision_flag, revision]
                    if alias_flag == "--alias" && revision_flag == "--alias-revision" =>
                {
                    Some(DiscoverySourceAliasRef {
                        alias: DiscoverySourceAliasId::from_u64(number(alias)?.get() as u64)
                            .map_err(|_| invalid())?,
                        revision: NonZeroU64::new(number(revision)?.get() as u64)
                            .ok_or_else(invalid)?,
                    })
                }
                _ => return Err(Failure::Usage),
            };
            Operation::Bind(DiscoveryCycleSourceInput {
                cycle,
                source,
                alias,
            })
        }
        _ => return Err(Failure::Usage),
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match operation {
        Operation::Bind(input) => {
            let saved = native::bind_discovery_cycle_source(&config, scope, input)
                .map_err(Failure::Content)?;
            line(output, saved.binding, Some(saved.replayed))
        }
        Operation::Inspect(cycle) => {
            match native::inspect_discovery_cycle_source(&config, scope, cycle)
                .map_err(Failure::Content)?
            {
                Some(record) => line(output, record, None),
                None => writeln!(output, "discovery cycle source observed: found false")
                    .map_err(|_| Failure::Content(NativeContentError::Output)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU32;
    use taviolo_runtime::{
        execution::native::DiscoverySourceIdentityInput,
        persistence::{
            acquisitions::DiscoveryCycleKey,
            local_authority::{ProvisioningKey, provision_local_scope},
        },
    };
    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("cycle-source metadata must not read stdin")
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
            "--cycle".into(),
            "1".into(),
        ];
        result.extend(tail.iter().map(OsString::from));
        result
    }
    #[test]
    fn cycle_source_scalar_and_complete_option_checks_precede_config_without_stdin_reads() {
        let missing = std::path::Path::new("missing-cycle-source-config");
        for (command, tail) in [
            (
                "bind-discovery-cycle-source",
                &["--source", "1", "--alias", "1", "--alias-revision", "1"][..],
            ),
            ("inspect-discovery-cycle-source", &[][..]),
        ] {
            let valid = args(command, missing, tail);
            for terminal in [true, false] {
                assert!(matches!(
                    execute(&valid, &mut Vec::new(), NoRead, terminal),
                    Err(Failure::Configuration(_))
                ));
                for index in if tail.is_empty() {
                    vec![4, 6, 8]
                } else {
                    vec![4, 6, 8, 10, 12, 14]
                } {
                    for value in ["0", "01", "-1", "1 ", "9223372036854775808"] {
                        let mut invalid = valid.clone();
                        invalid[index] = value.into();
                        let mut output = Vec::new();
                        let error = execute(&invalid, &mut output, NoRead, terminal).unwrap_err();
                        assert!(!matches!(error, Failure::Configuration(_)));
                        assert!(output.is_empty());
                    }
                }
            }
        }
        for tail in [
            vec!["--source", "1", "--alias", "1"],
            vec!["--source", "1", "--alias-revision", "1"],
            vec!["--source", "1", "--alias-revision", "1", "--alias", "1"],
            vec![
                "--source",
                "1",
                "--alias",
                "1",
                "--alias-revision",
                "1",
                "extra",
            ],
        ] {
            assert!(matches!(
                execute(
                    &args("bind-discovery-cycle-source", missing, &tail),
                    &mut Vec::new(),
                    NoRead,
                    false
                ),
                Err(Failure::Usage)
            ));
        }
        assert!(matches!(
            execute(
                &args(
                    "inspect-discovery-cycle-source",
                    missing,
                    &["--source", "1"]
                ),
                &mut Vec::new(),
                NoRead,
                true
            ),
            Err(Failure::Usage)
        ));
    }

    #[test]
    fn lost_cycle_binding_output_replays_original_after_close_and_releases_native_owner() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("cycle-binding-output").unwrap(),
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
            br#"{"namespace":"account","identifier":"stable"}"#.as_slice(),
        )
        .unwrap();
        native::register_discovery_source(&config, scope, &identity).unwrap();
        let cycle = native::open_discovery_cycle(
            &config,
            scope,
            &DiscoveryCycleKey::parse("owned").unwrap(),
            NonZeroU32::new(4).unwrap(),
        )
        .unwrap()
        .cycle
        .id;
        let input = args("bind-discovery-cycle-source", &path, &["--source", "1"]);
        struct PartialOutput(Vec<u8>);
        impl Write for PartialOutput {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.0.len() == 5 {
                    return Err(std::io::Error::other("owned output failure"));
                }
                let count = (5 - self.0.len()).min(bytes.len());
                self.0.extend_from_slice(&bytes[..count]);
                Ok(count)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut output = PartialOutput(Vec::new());
        assert!(matches!(
            execute(&input, &mut output, NoRead, true),
            Err(Failure::Content(NativeContentError::Output))
        ));
        assert_eq!(output.0.len(), 5);
        let original = native::inspect_discovery_cycle_source(&config, scope, cycle)
            .unwrap()
            .unwrap();
        native::close_discovery_cycle(&config, scope, cycle).unwrap();
        let mut retry = Vec::new();
        assert!(execute(&input, &mut retry, NoRead, false).is_ok());
        assert_eq!(
            String::from_utf8(retry).unwrap(),
            format!(
                "discovery cycle source saved: cycle 1, source 1, alias none, alias-revision none, bound-at {}, replayed true\n",
                original.bound_at
            )
        );
        let mut inspected = Vec::new();
        assert!(
            execute(
                &args("inspect-discovery-cycle-source", &path, &[]),
                &mut inspected,
                NoRead,
                true,
            )
            .is_ok()
        );
        assert_eq!(
            String::from_utf8(inspected).unwrap(),
            format!(
                "discovery cycle source observed: cycle 1, source 1, alias none, alias-revision none, bound-at {}\n",
                original.bound_at
            )
        );
        assert!(!root.join("acquisition.key").exists());
    }
}
