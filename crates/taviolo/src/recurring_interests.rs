use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::NonZeroI64,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{
        self, CandidateOrder, InitialBackfill, NativeContentError, RecurringInterestDesiredInput,
        RecurringInterestNameInput,
    },
    persistence::{
        acquisitions::IntervalCatchUp,
        local_authority::ProvisionedScope,
        recurring_interests::{RecurringInterestId, RecurringInterestSnapshot},
    },
};

pub(super) fn recognizes(command: &OsStr) -> bool {
    matches!(
        command.to_str(),
        Some(
            "revise-recurring-interest" | "find-recurring-interest" | "inspect-recurring-interest"
        )
    )
}
fn invalid() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn number<T: std::str::FromStr>(value: &OsStr) -> Result<T, Failure> {
    decimal::<String>(value)?.parse().map_err(|_| invalid())
}
#[derive(Clone, Copy)]
enum Operation {
    Revise(u64),
    Find,
    Inspect {
        id: RecurringInterestId,
        revision: u64,
    },
}
fn inherited<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "inherit".to_owned(), |value| value.to_string())
}
fn observed(
    output: &mut impl Write,
    snapshot: RecurringInterestSnapshot,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    let verb = if replayed.is_some() {
        "saved"
    } else {
        "observed"
    };
    let cadence = snapshot.discovery.cadence;
    let catch_up = cadence.map_or("inherit", |c| match c.catch_up {
        IntervalCatchUp::All => "all",
        IntervalCatchUp::Latest => "latest",
    });
    let (backfill, selection, admission) = match snapshot.discovery.initial_backfill {
        None => ("inherit", "inherit".to_owned(), "inherit".to_owned()),
        Some(InitialBackfill::Disabled) => ("disabled", "none".to_owned(), "none".to_owned()),
        Some(InitialBackfill::AllDiscovered { admission_limit }) => (
            "all-discovered",
            "none".to_owned(),
            admission_limit.to_string(),
        ),
        Some(InitialBackfill::MostRecentObserved {
            selection_limit,
            admission_limit,
        }) => (
            "most-recent-observed",
            selection_limit.to_string(),
            admission_limit.to_string(),
        ),
    };
    let order = snapshot
        .discovery
        .order
        .map_or("inherit", |order| match order {
            CandidateOrder::OldestObserved => "oldest-observed",
            CandidateOrder::NewestObserved => "newest-observed",
        });
    let replay = replayed.map_or_else(String::new, |value| format!(", replayed {value}"));
    writeln!(output, "recurring interest {verb}: interest {}, revision {}, source {}, profile-revision {}, enabled {}, interval-seconds {}, catch-up {catch_up}, item-limit {}, backfill {backfill}, selection-limit {selection}, admission-limit {admission}, order {order}, principal {}, library {}, recorded-at {}{replay}", snapshot.interest.id.get(), snapshot.revision, snapshot.interest.source.get(), snapshot.profile.revision, snapshot.enabled, inherited(cadence.map(|c| c.interval_seconds)), inherited(snapshot.discovery.recurring_item_limit), snapshot.interest.principal.0, snapshot.interest.library.0, snapshot.registered_at).map_err(|_| Failure::Content(NativeContentError::Output))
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
    let operation = match (command.to_str(), tail) {
        (Some("revise-recurring-interest"), [flag, expected]) if flag == "--expected-revision" => {
            let expected = number::<u64>(expected)?;
            if expected >= i64::MAX as u64 {
                return Err(invalid());
            }
            Operation::Revise(expected)
        }
        (Some("find-recurring-interest"), []) => Operation::Find,
        (Some("inspect-recurring-interest"), [id_flag, id, revision_flag, revision])
            if id_flag == "--interest" && revision_flag == "--revision" =>
        {
            Operation::Inspect {
                id: RecurringInterestId::from_u64(number::<NonZeroI64>(id)?.get() as u64)
                    .map_err(|_| invalid())?,
                revision: number::<NonZeroI64>(revision)?.get() as u64,
            }
        }
        _ => return Err(Failure::Usage),
    };
    let (desired, name) = match operation {
        Operation::Revise(_) => {
            if input_terminal {
                return Err(Failure::Content(NativeContentError::InputTerminal));
            }
            (
                Some(RecurringInterestDesiredInput::from_reader(input).map_err(Failure::Content)?),
                None,
            )
        }
        Operation::Find => {
            if input_terminal {
                return Err(Failure::Content(NativeContentError::InputTerminal));
            }
            (
                None,
                Some(RecurringInterestNameInput::from_reader(input).map_err(Failure::Content)?),
            )
        }
        Operation::Inspect { .. } => (None, None),
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match operation {
        Operation::Revise(expected) => {
            let saved = native::revise_recurring_interest(
                &config,
                scope,
                expected,
                desired.as_ref().ok_or_else(invalid)?,
            )
            .map_err(Failure::RecurringInterest)?;
            observed(output, saved.snapshot, Some(saved.replayed))
        }
        Operation::Find => match native::find_recurring_interest(
            &config,
            scope,
            name.as_ref().ok_or_else(invalid)?,
        )
        .map_err(Failure::RecurringInterest)?
        {
            Some(snapshot) => observed(output, snapshot, None),
            None => writeln!(output, "recurring interest observed: found false")
                .map_err(|_| Failure::Content(NativeContentError::Output)),
        },
        Operation::Inspect { id, revision } => {
            let snapshot = native::inspect_recurring_interest(&config, scope, id, revision)
                .map_err(Failure::RecurringInterest)?
                .ok_or_else(|| Failure::Content(NativeContentError::NotFound))?;
            observed(output, snapshot, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io, num::NonZeroU16, path::Path};
    use taviolo_runtime::persistence::{
        StateAuthority,
        local_authority::{ProvisioningKey, provision_local_scope},
        local_profiles::{BehaviorProfileInput, ProfileKey, revise_behavior_profile},
    };
    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("metadata and rejected syntax must not read input");
        }
    }
    fn arguments(
        command: &str,
        path: &Path,
        scope: ProvisionedScope,
        tail: &[&str],
    ) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            command.into(),
            "--config".into(),
            path.into(),
            "--principal".into(),
            scope.principal.0.to_string().into(),
            "--library".into(),
            scope.library.0.to_string().into(),
        ];
        args.extend(tail.iter().map(OsString::from));
        args
    }
    #[test]
    fn metadata_and_invalid_syntax_do_not_consume_input_or_open_missing_state() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing-operator.json");
        let scope = ProvisionedScope {
            principal: PrincipalId(1),
            library: LibraryId(1),
        };
        assert!(matches!(
            execute(
                &arguments(
                    "inspect-recurring-interest",
                    &missing,
                    scope,
                    &["--interest", "1", "--revision", "1"]
                ),
                &mut Vec::new(),
                NoRead,
                true
            ),
            Err(Failure::Configuration(_))
        ));
        assert!(matches!(
            execute(
                &arguments(
                    "find-recurring-interest",
                    &missing,
                    scope,
                    &["--extra", "1"]
                ),
                &mut Vec::new(),
                NoRead,
                false
            ),
            Err(Failure::Usage)
        ));
        assert!(matches!(
            execute(
                &arguments(
                    "revise-recurring-interest",
                    &missing,
                    scope,
                    &["--expected-revision", "9223372036854775807"]
                ),
                &mut Vec::new(),
                NoRead,
                false
            ),
            Err(Failure::Content(NativeContentError::InvalidInput))
        ));
        assert!(matches!(
            execute(
                &arguments("find-recurring-interest", &missing, scope, &[]),
                &mut Vec::new(),
                NoRead,
                true
            ),
            Err(Failure::Content(NativeContentError::InputTerminal))
        ));
        assert!(!missing.exists());
    }
    #[test]
    fn rejecting_writer_observes_acknowledged_native_close_and_exact_retry_recovers_original() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("interest-output-boundary").unwrap(),
        )
        .unwrap();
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
        revise_behavior_profile(
            &root,
            scope.library,
            &ProfileKey::parse("private-profile").unwrap(),
            0,
            &BehaviorProfileInput {
                parallelism: NonZeroU16::new(2),
                parent: None,
            },
        )
        .unwrap();
        let identity = native::DiscoverySourceIdentityInput::from_reader(
            br#"{"namespace":"owned","identifier":"source"}"#.as_slice(),
        )
        .unwrap();
        native::register_discovery_source(&config, scope, &identity).unwrap();
        struct Reject<'a>(&'a Path);
        impl Write for Reject<'_> {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                let _exclusive = StateAuthority::try_acquire(self.0)
                    .expect("store must be acknowledged closed before success output");
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let doc = br#"{"key":"private-interest","source":1,"profile":{"key":"private-profile","revision":1},"enabled":true}"#;
        let args = arguments(
            "revise-recurring-interest",
            &path,
            scope,
            &["--expected-revision", "0"],
        );
        assert!(matches!(
            execute(&args, &mut Reject(&root), doc.as_slice(), false),
            Err(Failure::Content(NativeContentError::Output))
        ));
        let mut output = Vec::new();
        execute(&args, &mut output, doc.as_slice(), false)
            .unwrap_or_else(|_| panic!("exact interest replay must succeed"));
        let output = String::from_utf8(output).unwrap();
        assert!(output.starts_with("recurring interest saved: interest 1, revision 1,"));
        assert!(output.ends_with(", replayed true\n"));
        assert!(!output.contains("private-interest") && !output.contains("private-profile"));
    }
}
