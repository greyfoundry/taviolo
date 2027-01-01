//! Explicit local operator commands, outbound capture and foreground TLS hosting.

#![forbid(unsafe_code)]

mod behavior_profiles;
mod browser_host;
mod browser_schema;
mod content;
mod discovery_aliases;
mod discovery_cycle_sources;
mod discovery_cycles;
mod discovery_intervals;
mod discovery_pages;
mod discovery_profiles;
mod discovery_sources;
mod recurring_interests;
mod source_configurations;
mod source_plans;
mod source_runs;

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, IsTerminal, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use taviolo_runtime::configuration::{BootstrapConfig, ConfigLoadError};
use taviolo_runtime::credentials::{
    CredentialError, LoginName, Password, PrincipalId, inspect_local_password,
    revoke_local_password, set_local_password,
};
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
  taviolo export-browser-schema-v1 --composition <session|http-queue|http-queue-control|http-queue-admission>
  taviolo serve-browser --config <path>
  serve-browser reads one bounded version-1 private host recipe from piped stdin only
  taviolo check-config --config <path>
  taviolo prepare-state --config <path>
  taviolo provision-local-scope --config <path> --request-key <key>
  taviolo revise-local-profile --config <path> --library <id> --profile-key <key> --expected-revision <n> --parallelism <n>
  taviolo explain-local-profile --config <path> --library <id> --profile-key <key> --revision <n>
  taviolo explain-local-profile --config <path> --library <id> --profile-key <key> --revision <n> --parallelism <n>
  taviolo open-discovery-cycle --config <path> --principal <id> --library <id> --cycle-key <key> --item-limit <n>
  taviolo inspect-discovery-cycle --config <path> --principal <id> --library <id> --cycle <id>
  taviolo close-discovery-cycle --config <path> --principal <id> --library <id> --cycle <id>
  taviolo admit-cycle-http --config <path> --principal <id> --library <id> --cycle <id> --item-key <key> --request-key <key> --max-bytes <n> --max-attempts <n> --max-pending <n>
  taviolo register-discovery-source|find-discovery-source --config <path> --principal <id> --library <id>
  register-discovery-source and find-discovery-source read bounded identity JSON from piped stdin only
  taviolo inspect-discovery-source --config <path> --principal <id> --library <id> --source <id>
  taviolo revise-recurring-interest --config <path> --principal <id> --library <id> --expected-revision <n>
  taviolo find-recurring-interest --config <path> --principal <id> --library <id>
  revise-recurring-interest and find-recurring-interest read bounded desired/key JSON from piped stdin only
  taviolo inspect-recurring-interest --config <path> --principal <id> --library <id> --interest <id> --revision <n>
  taviolo revise-discovery-source-alias --config <path> --principal <id> --library <id> --expected-revision <n> --target-source <none-or-id> --observed-at <UTC-seconds>
  taviolo resolve-discovery-source-alias --config <path> --principal <id> --library <id>
  revise-discovery-source-alias and resolve-discovery-source-alias read bounded name JSON from piped stdin only
  taviolo inspect-discovery-source-alias --config <path> --principal <id> --library <id> --alias <id> --revision <n>
  taviolo bind-discovery-cycle-source --config <path> --principal <id> --library <id> --cycle <id> --source <id> [--alias <id> --alias-revision <n>]
  taviolo inspect-discovery-cycle-source --config <path> --principal <id> --library <id> --cycle <id>
  taviolo record-discovery-page --config <path> --principal <id> --library <id> --cycle <id> --expected-previous <n> --observed-at <UTC-seconds> --end <more-or-exhausted>
  record-discovery-page reads bounded page observations from piped stdin only
  taviolo inspect-discovery-page --config <path> --principal <id> --library <id> --cycle <id> --sequence <n>
  taviolo inspect-discovery-page-head --config <path> --principal <id> --library <id> --cycle <id>
  taviolo revise-interval-schedule --config <path> --principal <id> --library <id> --expected-revision <n> --anchor <UTC-seconds> --interval-seconds <n> --catch-up <all-or-latest> --item-limit <n>
  revise-interval-schedule reads a bounded key document from piped stdin only
  taviolo inspect-interval-schedule --config <path> --principal <id> --library <id> --schedule <id> --revision <n>
  taviolo plan-next-interval-cycle --config <path> --principal <id> --library <id> --schedule <id> --revision <n> --previous-tick <none-or-n> --observed-at <UTC-seconds>
  taviolo inspect-feed-source-run|inspect-feed-source-run-observation --config <path> --principal <id> --library <id> --run <id>
  taviolo inspect-opds2-source-run|inspect-opds2-source-run-observation --config <path> --principal <id> --library <id> --run <id>
  taviolo inspect-opds12-source-run|inspect-opds12-source-run-observation --config <path> --principal <id> --library <id> --run <id>
  source-run metadata commands read no stdin and start no source request or work claim
  taviolo bind-feed-source-schedule --config <path> --principal <id> --library <id> --interest <id> --schedule <id>
  taviolo inspect-feed-source-schedule --config <path> --principal <id> --library <id> --interest <id>
  taviolo plan-next-feed-source-run --config <path> --principal <id> --library <id> --mode <observe-or-pending-drain>
  taviolo bind-opds2-source-schedule --config <path> --principal <id> --library <id> --interest <id> --schedule <id>
  taviolo inspect-opds2-source-schedule --config <path> --principal <id> --library <id> --interest <id>
  taviolo plan-next-opds2-source-run --config <path> --principal <id> --library <id> --mode <observe-or-pending-drain>
  taviolo bind-opds12-source-schedule --config <path> --principal <id> --library <id> --interest <id> --schedule <id>
  taviolo inspect-opds12-source-schedule --config <path> --principal <id> --library <id> --interest <id>
  taviolo plan-next-opds12-source-run --config <path> --principal <id> --library <id> --mode <observe-or-pending-drain>
  source-run planning reads one bounded complete JSON recipe; binding commands read no stdin
  taviolo revise-feed-source-configuration --config <path> --principal <id> --library <id> --source <id> --expected-revision <n>
  taviolo inspect-feed-source-configuration --config <path> --principal <id> --library <id> --source <id> --revision <n>
  taviolo inspect-feed-source-configuration-head --config <path> --principal <id> --library <id> --source <id>
  taviolo revise-opds2-source-configuration --config <path> --principal <id> --library <id> --source <id> --expected-revision <n>
  taviolo inspect-opds2-source-configuration --config <path> --principal <id> --library <id> --source <id> --revision <n>
  taviolo inspect-opds2-source-configuration-head --config <path> --principal <id> --library <id> --source <id>
  taviolo revise-opds12-source-configuration --config <path> --principal <id> --library <id> --source <id> --expected-revision <n>
  taviolo inspect-opds12-source-configuration --config <path> --principal <id> --library <id> --source <id> --revision <n>
  taviolo inspect-opds12-source-configuration-head --config <path> --principal <id> --library <id> --source <id>
  source-configuration revisions read bounded private JSON from piped stdin; metadata commands read none
  taviolo revise-discovery-profile --config <path> --library <id> --expected-revision <n>
  taviolo explain-discovery-profile --config <path> --library <id> --revision <n>
  discovery-profile commands read bounded desired or current-context JSON from piped stdin only
  taviolo revise-behavior-profile --config <path> --library <id> --profile-key <key> --expected-revision <n> --parallelism <inherit-or-n> [--parent-profile <key> --parent-revision <n>]
  taviolo explain-behavior-profile --config <path> --library <id> --profile-key <key> --revision <n> [--parallelism <n>]
  taviolo set-local-password --config <path> --principal <id> --login-name <name> --expected-revision <n>
  taviolo revoke-local-password --config <path> --principal <id> --expected-revision <n>
  taviolo inspect-local-password --config <path> --principal <id>
  set-local-password reads one bounded password line from piped stdin only
  taviolo grant-local-download|revoke-local-download --config <path> --principal <id> --library <id>
  taviolo fetch-http --config <path> --principal <id> --library <id> --request-key <key> --max-bytes <n> --max-temp-bytes <n> [--pin-origin <origin> --pin-address <ip>]
  fetch-http reads one bounded source URL line from piped stdin only
  taviolo inspect-http --config <path> --principal <id> --library <id> --job <id>
  taviolo cancel-http --config <path> --principal <id> --library <id> --job <id>
  taviolo list-http --config <path> --principal <id> --library <id> --after-job <0-or-id> --limit <1..255>
  taviolo list-http-json-v1 --config <path> --principal <id> --library <id> --after-job <0-or-id> --limit <1..255>
  taviolo verify-asset|read-asset --config <path> --principal <id> --library <id> --asset <id>
  taviolo recover-http-partials --config <path> --after-job <0-or-id> --limit <1..255>
  taviolo retry-http-partials --config <path> --after-job <0-or-id> --limit <1..255> --not-before <UTC-seconds>
  taviolo recover-prepared-assets --config <path> --after-job <0-or-id> --limit <1..255>
  taviolo list-retained-partials --config <path> --after-stage <0-or-stage-id> --limit <1..255>
  taviolo cleanup-retained-partial --config <path> --stage <stage-id>
  taviolo list-source-cooldowns --config <path> --after-cooldown <0-or-id> --limit <1..255>
  taviolo clear-source-cooldown --config <path> --cooldown <id> --expected-revision <n>
";

enum Failure {
    Usage,
    Configuration(ConfigLoadError),
    Database(DatabaseError),
    Authority(AuthorityError),
    Profile(ProfileStoreError),
    Credential(CredentialError),
    PasswordTerminal,
    Output,
    Content(taviolo_runtime::execution::native::NativeContentError),
    RecurringInterest(taviolo_runtime::execution::native::NativeRecurringInterestError),
    BrowserOperator(taviolo_runtime::execution::native::BrowserOperatorError),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => f.write_str(USAGE),
            Self::Configuration(error) => write!(f, "{error}"),
            Self::Database(error) => write!(f, "{error}"),
            Self::Authority(error) => write!(f, "{error}"),
            Self::Profile(error) => write!(f, "{error}"),
            Self::Credential(error) => write!(f, "{error}"),
            Self::PasswordTerminal => f.write_str("password input must come from piped stdin"),
            Self::Output => f.write_str("offline command output failed"),
            Self::Content(error) => error.fmt(f),
            Self::RecurringInterest(error) => error.fmt(f),
            Self::BrowserOperator(error) => error.fmt(f),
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
    if arguments
        .first()
        .is_some_and(|command| command == "serve-browser")
    {
        let input = io::stdin();
        return browser_host::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| command == "export-browser-schema-v1")
    {
        return browser_schema::execute(arguments, output);
    }
    if arguments
        .first()
        .is_some_and(|command| source_runs::recognizes(command))
    {
        return source_runs::execute(arguments, output);
    }
    if arguments
        .first()
        .is_some_and(|command| source_plans::recognizes(command))
    {
        let input = io::stdin();
        return source_plans::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| source_configurations::recognizes(command))
    {
        let input = io::stdin();
        return source_configurations::execute(
            arguments,
            output,
            input.lock(),
            input.is_terminal(),
        );
    }

    if arguments
        .first()
        .is_some_and(|command| discovery_profiles::recognizes(command))
    {
        let input = io::stdin();
        return discovery_profiles::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| recurring_interests::recognizes(command))
    {
        let input = io::stdin();
        return recurring_interests::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| discovery_intervals::recognizes(command))
    {
        let input = io::stdin();
        return discovery_intervals::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| discovery_pages::recognizes(command))
    {
        let input = io::stdin();
        return discovery_pages::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| discovery_cycle_sources::recognizes(command))
    {
        let input = io::stdin();
        return discovery_cycle_sources::execute(
            arguments,
            output,
            input.lock(),
            input.is_terminal(),
        );
    }
    if arguments
        .first()
        .is_some_and(|command| discovery_aliases::recognizes(command))
    {
        let input = io::stdin();
        return discovery_aliases::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| discovery_sources::recognizes(command))
    {
        let input = io::stdin();
        return discovery_sources::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| discovery_cycles::recognizes(command))
    {
        let input = io::stdin();
        return discovery_cycles::execute(arguments, output, input.lock(), input.is_terminal());
    }
    if arguments
        .first()
        .is_some_and(|command| content::recognizes(command))
    {
        let input = io::stdin();
        return content::execute(
            arguments,
            output,
            input.lock(),
            input.is_terminal(),
            io::stdout().is_terminal(),
        );
    }
    if arguments.len() == 1 && arguments[0] == "--help" {
        return output
            .write_all(USAGE.as_bytes())
            .map_err(|_| Failure::Output);
    }
    if arguments
        .first()
        .is_some_and(|command| behavior_profiles::recognizes(command))
    {
        return behavior_profiles::execute(arguments, output);
    }
    if arguments.first().is_some_and(|command| {
        matches!(
            command.to_str(),
            Some("set-local-password" | "revoke-local-password" | "inspect-local-password")
        )
    }) {
        let input = io::stdin();
        let terminal = input.is_terminal();
        return execute_password(arguments, output, input.lock(), terminal);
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

fn credential_decimal<T: std::str::FromStr>(value: &OsStr) -> Result<T, Failure> {
    decimal(value).map_err(|error| match error {
        Failure::Profile(ProfileStoreError::InvalidRequest) => {
            Failure::Credential(CredentialError::InvalidRequest)
        }
        other => other,
    })
}

fn execute_password(
    arguments: &[OsString],
    output: &mut impl Write,
    input: impl Read,
    terminal: bool,
) -> Result<(), Failure> {
    let [command, flag, source, principal_flag, principal, tail @ ..] = arguments else {
        return Err(Failure::Usage);
    };
    if flag != "--config" || principal_flag != "--principal" {
        return Err(Failure::Usage);
    }
    let (login, expected) = match (command.to_str(), tail) {
        (Some("set-local-password"), [login_flag, login, revision_flag, revision])
            if login_flag == "--login-name" && revision_flag == "--expected-revision" =>
        {
            (Some(login), Some(revision))
        }
        (Some("revoke-local-password"), [revision_flag, revision])
            if revision_flag == "--expected-revision" =>
        {
            (None, Some(revision))
        }
        (Some("inspect-local-password"), []) => (None, None),
        _ => return Err(Failure::Usage),
    };
    let principal = PrincipalId(credential_decimal(principal)?);
    let expected: Option<u64> = expected
        .map(|value| credential_decimal(value))
        .transpose()?;
    if principal.0 == 0
        || principal.0 > i64::MAX as u128
        || expected.is_some_and(|value| {
            value > i64::MAX as u64
                || (login.is_some() && value == i64::MAX as u64)
                || (login.is_none() && value == 0)
        })
    {
        return Err(Failure::Credential(CredentialError::InvalidRequest));
    }
    let login = login
        .map(|value| {
            value
                .to_str()
                .ok_or(Failure::Credential(CredentialError::InvalidLoginName))
                .and_then(|value| LoginName::parse(value).map_err(Failure::Credential))
        })
        .transpose()?;
    let password = if login.is_some() {
        if terminal {
            return Err(Failure::PasswordTerminal);
        }
        Some(Password::from_reader(input).map_err(Failure::Credential)?)
    } else {
        None
    };
    let config = BootstrapConfig::from_file(Path::new(source)).map_err(Failure::Configuration)?;
    let (verb, status) = match (login, expected, password) {
        (Some(login), Some(expected), Some(password)) => (
            "set",
            Some(
                set_local_password(config.state_root(), principal, &login, expected, password)
                    .map_err(Failure::Credential)?,
            ),
        ),
        (None, Some(expected), None) => (
            "revoked",
            Some(
                revoke_local_password(config.state_root(), principal, expected)
                    .map_err(Failure::Credential)?,
            ),
        ),
        (None, None, None) => (
            "credential",
            inspect_local_password(config.state_root(), principal).map_err(Failure::Credential)?,
        ),
        _ => return Err(Failure::Usage),
    };
    match status {
        Some(status) => writeln!(
            output,
            "local password {verb}: revision {}, enabled {}",
            status.revision, status.enabled
        ),
        None => writeln!(output, "local password credential: absent"),
    }
    .map_err(|_| Failure::Output)
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    match execute(&arguments, &mut io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            ExitCode::from(
                if matches!(
                    error,
                    Failure::Content(
                        taviolo_runtime::execution::native::NativeContentError::Interrupted
                    )
                ) {
                    130
                } else if matches!(error, Failure::Usage) {
                    2
                } else {
                    1
                },
            )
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
    fn terminal_password_entry_is_rejected_before_secret_or_config_reading() {
        struct NeverRead;
        impl Read for NeverRead {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                panic!("terminal secret input must not be read");
            }
        }
        let arguments: Vec<OsString> = [
            "set-local-password",
            "--config",
            "missing.json",
            "--principal",
            "1",
            "--login-name",
            "user",
            "--expected-revision",
            "0",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        assert!(matches!(
            execute_password(&arguments, &mut Vec::new(), NeverRead, true),
            Err(Failure::PasswordTerminal)
        ));
    }

    #[test]
    fn rejected_password_output_preserves_commit_and_requires_inspection() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let source = directory.path().join("operator.json");
        std::fs::write(
            &source,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":4}),
            )
            .unwrap(),
        )
        .unwrap();
        provision_local_scope(&root, &ProvisioningKey::parse("initial").unwrap()).unwrap();
        let arguments = [
            OsString::from("set-local-password"),
            "--config".into(),
            source.into_os_string(),
            "--principal".into(),
            "1".into(),
            "--login-name".into(),
            "synthetic-user".into(),
            "--expected-revision".into(),
            "0".into(),
        ];
        assert!(matches!(
            execute_password(
                &arguments,
                &mut RejectOutput,
                &b"synthetic password\n"[..],
                false
            ),
            Err(Failure::Output)
        ));
        assert_eq!(
            inspect_local_password(&root, PrincipalId(1))
                .unwrap()
                .unwrap()
                .revision,
            1
        );
        assert!(matches!(
            execute_password(
                &arguments,
                &mut Vec::new(),
                &b"synthetic password\n"[..],
                false
            ),
            Err(Failure::Credential(CredentialError::Conflict))
        ));
        assert_eq!(
            inspect_local_password(&root, PrincipalId(1))
                .unwrap()
                .unwrap()
                .revision,
            1
        );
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
