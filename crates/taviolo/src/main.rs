//! Explicit offline operator commands; no listener or long-lived state store.

#![forbid(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use taviolo_runtime::configuration::{BootstrapConfig, ConfigLoadError};
use taviolo_runtime::persistence::local_authority::{
    AuthorityError, ProvisioningKey, provision_local_scope,
};
use taviolo_runtime::persistence::local_profiles::{
    LibraryId, ProfileKey, ProfileStoreError, ProfileValueSource, explain_local_profile,
    revise_local_profile,
};
use taviolo_runtime::persistence::{DatabaseError, prepare_database};

const USAGE: &str = "usage:
  taviolo --help
  taviolo check-config --config <path>
  taviolo prepare-state --config <path>
  taviolo provision-local-scope --config <path> --request-key <key>
  taviolo revise-local-profile --config <path> --library <id> --profile-key <key> --expected-revision <n> --parallelism <n>
  taviolo explain-local-profile --config <path> --library <id> --profile-key <key> --revision <n>
  taviolo explain-local-profile --config <path> --library <id> --profile-key <key> --revision <n> --parallelism <n>
";

enum Failure {
    Usage,
    Configuration(ConfigLoadError),
    Database(DatabaseError),
    Authority(AuthorityError),
    Profile(ProfileStoreError),
    Output,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => f.write_str(USAGE),
            Self::Configuration(error) => write!(f, "{error}"),
            Self::Database(error) => write!(f, "{error}"),
            Self::Authority(error) => write!(f, "{error}"),
            Self::Profile(error) => write!(f, "{error}"),
            Self::Output => f.write_str("offline command output failed"),
        }
    }
}

fn decimal<T: std::str::FromStr>(value: &OsStr) -> Result<T, Failure> {
    let value = value.to_str().ok_or(Failure::Usage)?;
    if value.is_empty()
        || !value.bytes().all(|byte| byte.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(Failure::Usage);
    }
    value
        .parse()
        .map_err(|_| Failure::Profile(ProfileStoreError::InvalidRequest))
}

fn execute_profile(arguments: &[OsString], output: &mut impl Write) -> Result<(), Failure> {
    let [
        command,
        option,
        source,
        library_option,
        library,
        key_option,
        key,
        revision_option,
        revision,
        tail @ ..,
    ] = arguments
    else {
        return Err(Failure::Usage);
    };
    let revise = command == "revise-local-profile";
    if option != "--config"
        || library_option != "--library"
        || key_option != "--profile-key"
        || (revise && revision_option != "--expected-revision")
        || (!revise && revision_option != "--revision")
    {
        return Err(Failure::Usage);
    }
    let parallelism = match (revise, tail) {
        (_, [flag, value]) if flag == "--parallelism" => Some(value),
        (false, []) => None,
        _ => return Err(Failure::Usage),
    };
    let library = LibraryId(decimal(library)?);
    let revision: u64 = decimal(revision)?;
    let parallelism: Option<u16> = parallelism.map(|value| decimal(value)).transpose()?;
    if library.0 == 0
        || library.0 > i64::MAX as u128
        || revision > i64::MAX as u64
        || (revise && revision == i64::MAX as u64)
        || (!revise && revision == 0)
        || parallelism == Some(0)
    {
        return Err(Failure::Profile(ProfileStoreError::InvalidRequest));
    }
    let key = key
        .to_str()
        .ok_or(Failure::Profile(ProfileStoreError::InvalidProfileKey))?;
    let key = ProfileKey::parse(key).map_err(Failure::Profile)?;
    let config = BootstrapConfig::from_file(Path::new(source)).map_err(Failure::Configuration)?;
    if revise {
        let parallelism = parallelism.ok_or(Failure::Usage)?;
        let snapshot =
            revise_local_profile(config.state_root(), library, &key, revision, parallelism)
                .map_err(Failure::Profile)?;
        writeln!(
            output,
            "local profile revised: revision {}, parallelism {}",
            snapshot.revision, snapshot.parallelism
        )
        .map_err(|_| Failure::Output)
    } else {
        let explanation = explain_local_profile(
            config.state_root(),
            library,
            &key,
            revision,
            parallelism,
            config.max_parallelism().get(),
        )
        .map_err(Failure::Profile)?;
        let source = match explanation.source {
            ProfileValueSource::StoredRevision => "stored-revision",
            ProfileValueSource::ExplicitOverride => "explicit-override",
        };
        writeln!(
            output,
            "local profile explained: revision {}, stored {}, effective {}, source {}, ceiling {}",
            explanation.snapshot.revision,
            explanation.snapshot.parallelism,
            explanation.effective_parallelism,
            source,
            explanation.operator_ceiling
        )
        .map_err(|_| Failure::Output)
    }
}

fn execute(arguments: &[OsString], output: &mut impl Write) -> Result<(), Failure> {
    if arguments.len() == 1 && arguments[0] == "--help" {
        return output
            .write_all(USAGE.as_bytes())
            .map_err(|_| Failure::Output);
    }
    if arguments.first().is_some_and(|command| {
        command == "revise-local-profile" || command == "explain-local-profile"
    }) {
        return execute_profile(arguments, output);
    }
    if let [command, option, source, key_option, key] = arguments {
        if command != "provision-local-scope"
            || option != "--config"
            || key_option != "--request-key"
        {
            return Err(Failure::Usage);
        }
        let key = key
            .to_str()
            .ok_or(Failure::Authority(AuthorityError::InvalidRequestKey))?;
        let key = ProvisioningKey::parse(key).map_err(Failure::Authority)?;
        let config =
            BootstrapConfig::from_file(Path::new(source)).map_err(Failure::Configuration)?;
        let scope = provision_local_scope(config.state_root(), &key).map_err(Failure::Authority)?;
        return writeln!(
            output,
            "local scope provisioned: principal {}, library {}",
            scope.principal.0, scope.library.0
        )
        .map_err(|_| Failure::Output);
    }
    let [command, option, source] = arguments else {
        return Err(Failure::Usage);
    };
    if option != "--config" || (command != "check-config" && command != "prepare-state") {
        return Err(Failure::Usage);
    }
    let config = BootstrapConfig::from_file(Path::new(source)).map_err(Failure::Configuration)?;
    if command == "check-config" {
        writeln!(output, "bootstrap configuration is valid").map_err(|_| Failure::Output)
    } else {
        let report = prepare_database(config.state_root()).map_err(Failure::Database)?;
        writeln!(
            output,
            "database prepared: schema {}, SQLite {}",
            report.schema_version, report.sqlite_version
        )
        .map_err(|_| Failure::Output)
    }
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    match execute(&arguments, &mut io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            ExitCode::from(if matches!(error, Failure::Usage) {
                2
            } else {
                1
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::io::{self, Write};

    struct RejectOutput;

    impl Write for RejectOutput {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "sensitive-output-detail",
            ))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn output_failure_has_fixed_message_instead_of_panicking() {
        let error = execute(&[OsString::from("--help")], &mut RejectOutput).unwrap_err();
        assert!(matches!(error, Failure::Output));
        assert_eq!(error.to_string(), "offline command output failed");
    }

    #[test]
    fn rejected_profile_output_recovers_original_target_even_after_a_later_edit() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let source = directory.path().join("operator.json");
        std::fs::write(
            &source,
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1, "state_root": root, "max_parallelism": 4
            }))
            .unwrap(),
        )
        .unwrap();
        provision_local_scope(&root, &ProvisioningKey::parse("first").unwrap()).unwrap();
        let mut arguments: Vec<OsString> = [
            "revise-local-profile",
            "--config",
            "",
            "--library",
            "1",
            "--profile-key",
            "normal",
            "--expected-revision",
            "0",
            "--parallelism",
            "3",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        arguments[2] = source.into_os_string();
        assert!(matches!(
            execute(&arguments, &mut RejectOutput),
            Err(Failure::Output)
        ));
        let mut later = arguments.clone();
        later[8] = OsString::from("1");
        later[10] = OsString::from("5");
        let mut output = Vec::new();
        assert!(execute(&later, &mut output).is_ok());
        assert_eq!(
            output,
            b"local profile revised: revision 2, parallelism 5\n"
        );
        output.clear();
        assert!(execute(&arguments, &mut output).is_ok());
        assert_eq!(
            output,
            b"local profile revised: revision 1, parallelism 3\n"
        );
    }

    #[test]
    fn rejected_provisioning_output_can_retry_the_same_key_without_new_identity() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let source = directory.path().join("operator.json");
        std::fs::write(
            &source,
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1, "state_root": root, "max_parallelism": 4
            }))
            .unwrap(),
        )
        .unwrap();
        let arguments = [
            OsString::from("provision-local-scope"),
            OsString::from("--config"),
            source.into_os_string(),
            OsString::from("--request-key"),
            OsString::from("retry"),
        ];
        assert!(matches!(
            execute(&arguments, &mut RejectOutput),
            Err(Failure::Output)
        ));
        let mut output = Vec::new();
        assert!(execute(&arguments, &mut output).is_ok());
        assert_eq!(output, b"local scope provisioned: principal 1, library 1\n");
    }
}
