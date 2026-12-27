use super::{Failure, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::Write,
    num::NonZeroU16,
    path::Path,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    persistence::local_profiles::{
        BehaviorProfileInput, BehaviorProfileValueSource, LibraryId, ProfileKey, ProfileParent,
        ProfileResolutionContext, ProfileStoreError, explain_behavior_profile,
        revise_behavior_profile,
    },
};

pub(super) fn recognizes(command: &OsStr) -> bool {
    command == "revise-behavior-profile" || command == "explain-behavior-profile"
}
fn key(value: &OsStr) -> Result<ProfileKey, Failure> {
    ProfileKey::parse(
        value
            .to_str()
            .ok_or(Failure::Profile(ProfileStoreError::InvalidProfileKey))?,
    )
    .map_err(Failure::Profile)
}
fn parent(arguments: &[OsString]) -> Result<Option<ProfileParent>, Failure> {
    match arguments {
        [] => Ok(None),
        [key_flag, name, revision_flag, raw]
            if key_flag == "--parent-profile" && revision_flag == "--parent-revision" =>
        {
            let revision: u64 = decimal(raw)?;
            if revision == 0 || revision > i64::MAX as u64 {
                return Err(Failure::Profile(ProfileStoreError::InvalidRequest));
            }
            Ok(Some(ProfileParent {
                key: key(name)?,
                revision,
            }))
        }
        _ => Err(Failure::Usage),
    }
}

pub(super) fn execute(arguments: &[OsString], output: &mut impl Write) -> Result<(), Failure> {
    let [
        command,
        config_flag,
        path,
        library_flag,
        library,
        key_flag,
        name,
        revision_flag,
        raw_revision,
        tail @ ..,
    ] = arguments
    else {
        return Err(Failure::Usage);
    };
    let revise = command == "revise-behavior-profile";
    if config_flag != "--config"
        || library_flag != "--library"
        || key_flag != "--profile-key"
        || (revise && revision_flag != "--expected-revision")
        || (!revise && revision_flag != "--revision")
    {
        return Err(Failure::Usage);
    }
    let library = LibraryId(decimal(library)?);
    let revision: u64 = decimal(raw_revision)?;
    if library.0 == 0
        || library.0 > i64::MAX as u128
        || revision > i64::MAX as u64
        || (revise && revision == i64::MAX as u64)
        || (!revise && revision == 0)
    {
        return Err(Failure::Profile(ProfileStoreError::InvalidRequest));
    }
    let name = key(name)?;
    if revise {
        let [flag, value, parents @ ..] = tail else {
            return Err(Failure::Usage);
        };
        if flag != "--parallelism" {
            return Err(Failure::Usage);
        }
        let parallelism = if value == "inherit" {
            None
        } else {
            Some(
                NonZeroU16::new(decimal(value)?)
                    .ok_or(Failure::Profile(ProfileStoreError::InvalidRequest))?,
            )
        };
        let input = BehaviorProfileInput {
            parallelism,
            parent: parent(parents)?,
        };
        let config = BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
        let snapshot =
            revise_behavior_profile(config.state_root(), library, &name, revision, &input)
                .map_err(Failure::Profile)?;
        writeln!(
            output,
            "behavior profile: schema {}, revision {}, parallelism {}, parent revision {}",
            snapshot.schema_version,
            snapshot.revision,
            snapshot
                .parallelism
                .map_or_else(|| "inherited".to_owned(), |n| n.to_string()),
            snapshot.parent.as_ref().map_or(0, |p| p.revision)
        )
        .map_err(|_| Failure::Output)
    } else {
        let operation_parallelism = match tail {
            [] => None,
            [flag, value] if flag == "--parallelism" => Some(decimal(value)?),
            _ => return Err(Failure::Usage),
        };
        let config = BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
        let explanation = explain_behavior_profile(
            config.state_root(),
            library,
            &name,
            revision,
            ProfileResolutionContext {
                default_parallelism: 1,
                group_parallelism: None,
                operation_parallelism,
                operator_ceiling: config.max_parallelism().get(),
            },
        )
        .map_err(Failure::Profile)?;
        let source = match explanation.source {
            BehaviorProfileValueSource::Default => "Default",
            BehaviorProfileValueSource::ProfileRevision(_) => "ProfileRevision",
            BehaviorProfileValueSource::GroupOverride => "GroupOverride",
            BehaviorProfileValueSource::OperationOverride => "OperationOverride",
        };
        writeln!(output,"behavior profile explained: schema {}, revision {}, parallelism {}, source {}, hops {}, ceiling {}",
            explanation.snapshot.schema_version,explanation.snapshot.revision,explanation.effective_parallelism,
            source,explanation.lineage.len(),explanation.operator_ceiling).map_err(|_|Failure::Output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grammar_key_revision_and_scalar_bounds_precede_configuration_access() {
        let args = |command: &str, revision: &str, tail: &[&str]| {
            let mut values: Vec<OsString> = [
                command,
                "--config",
                "missing-profile-config",
                "--library",
                "1",
                "--profile-key",
                "valid",
                if command == "revise-behavior-profile" {
                    "--expected-revision"
                } else {
                    "--revision"
                },
                revision,
            ]
            .into_iter()
            .map(Into::into)
            .collect();
            values.extend(tail.iter().map(OsString::from));
            values
        };
        for tail in [
            vec!["--parallelism", "0"],
            vec!["--parallelism", "65536"],
            vec![
                "--parallelism",
                "inherit",
                "--parent-profile",
                "valid",
                "--parent-revision",
                "0",
            ],
        ] {
            assert!(matches!(
                execute(
                    &args("revise-behavior-profile", "0", &tail),
                    &mut Vec::new()
                ),
                Err(Failure::Profile(_))
            ));
        }
        assert!(matches!(
            execute(
                &args("revise-behavior-profile", "0", &["--parallelism", "01"]),
                &mut Vec::new()
            ),
            Err(Failure::Usage)
        ));
        assert!(matches!(
            execute(
                &args(
                    "revise-behavior-profile",
                    "9223372036854775807",
                    &["--parallelism", "inherit"]
                ),
                &mut Vec::new()
            ),
            Err(Failure::Profile(ProfileStoreError::InvalidRequest))
        ));
        assert!(matches!(
            execute(&args("explain-behavior-profile", "0", &[]), &mut Vec::new()),
            Err(Failure::Profile(ProfileStoreError::InvalidRequest))
        ));
        assert!(matches!(
            execute(
                &args(
                    "revise-behavior-profile",
                    "0",
                    &["--parallelism", "inherit", "--parent-profile", "parent"]
                ),
                &mut Vec::new()
            ),
            Err(Failure::Usage)
        ));
    }

    struct RejectOutput;
    impl Write for RejectOutput {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("fixture output detail"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    #[test]
    fn lost_output_recovers_the_original_committed_sparse_revision() {
        use taviolo_runtime::persistence::local_authority::{
            ProvisioningKey, provision_local_scope,
        };
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let library =
            provision_local_scope(&root, &ProvisioningKey::parse("output-profile").unwrap())
                .unwrap()
                .library;
        let config = directory.path().join("config.json");
        std::fs::write(
            &config,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":8}),
            )
            .unwrap(),
        )
        .unwrap();
        let mut args: Vec<OsString> = vec![
            "revise-behavior-profile".into(),
            "--config".into(),
            config.as_os_str().to_owned(),
            "--library".into(),
            library.0.to_string().into(),
        ];
        args.extend(
            [
                "--profile-key",
                "child",
                "--expected-revision",
                "0",
                "--parallelism",
                "inherit",
            ]
            .into_iter()
            .map(OsString::from),
        );
        assert!(matches!(
            execute(&args, &mut RejectOutput),
            Err(Failure::Output)
        ));
        let stored = explain_behavior_profile(
            &root,
            library,
            &ProfileKey::parse("child").unwrap(),
            1,
            ProfileResolutionContext {
                default_parallelism: 1,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
        )
        .unwrap();
        assert_eq!(stored.snapshot.schema_version, 2);
        assert_eq!(stored.snapshot.revision, 1);
        assert_eq!(stored.snapshot.parallelism, None);
        let mut output = Vec::new();
        assert!(execute(&args, &mut output).is_ok());
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "behavior profile: schema 2, revision 1, parallelism inherited, parent revision 0\n"
        );
    }
}
