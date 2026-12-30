use super::{Failure, LibraryId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::{NonZeroI64, NonZeroU32},
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{
        self, CandidateOrder, DiscoveryProfileDesiredInput, DiscoveryProfileExplanationInput,
        InitialBackfill, NativeContentError,
    },
    persistence::{
        acquisitions::IntervalCatchUp,
        local_profiles::{BehaviorProfileValueSource, DiscoveryProfileValueSource},
    },
};

pub(super) fn recognizes(command: &OsStr) -> bool {
    matches!(
        command.to_str(),
        Some("revise-discovery-profile" | "explain-discovery-profile")
    )
}
fn invalid() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn number<T: std::str::FromStr>(value: &OsStr) -> Result<T, Failure> {
    decimal::<String>(value)?.parse().map_err(|_| invalid())
}
fn inherited<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "inherit".to_owned(), |v| v.to_string())
}
fn fields(
    interval: Option<NonZeroU32>,
    catch_up: Option<IntervalCatchUp>,
    limit: Option<NonZeroU32>,
    backfill: Option<InitialBackfill>,
    order: Option<CandidateOrder>,
) -> String {
    let catch_up = match catch_up {
        None => "inherit",
        Some(IntervalCatchUp::All) => "all",
        Some(IntervalCatchUp::Latest) => "latest",
    };
    let (backfill, selection, admission) = match backfill {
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
    let order = match order {
        None => "inherit",
        Some(CandidateOrder::OldestObserved) => "oldest-observed",
        Some(CandidateOrder::NewestObserved) => "newest-observed",
    };
    format!(
        "interval-seconds {}, catch-up {catch_up}, item-limit {}, backfill {backfill}, selection-limit {selection}, admission-limit {admission}, order {order}",
        inherited(interval),
        inherited(limit)
    )
}
fn parallelism_source(source: &BehaviorProfileValueSource) -> String {
    match source {
        BehaviorProfileValueSource::Default => "default".to_owned(),
        BehaviorProfileValueSource::ProfileRevision(p) => {
            format!("profile-revision:{}", p.revision)
        }
        BehaviorProfileValueSource::GroupOverride => "group".to_owned(),
        BehaviorProfileValueSource::OperationOverride => "operation".to_owned(),
    }
}
fn discovery_source(source: &DiscoveryProfileValueSource) -> String {
    match source {
        DiscoveryProfileValueSource::Default => "default".to_owned(),
        DiscoveryProfileValueSource::ProfileRevision(p) => {
            format!("profile-revision:{}", p.revision)
        }
        DiscoveryProfileValueSource::GroupOverride => "group".to_owned(),
        DiscoveryProfileValueSource::SubscriptionOverride => "subscription".to_owned(),
        DiscoveryProfileValueSource::OperationOverride => "operation".to_owned(),
    }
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
        library_flag,
        library,
        revision_flag,
        revision,
    ] = arguments
    else {
        return Err(Failure::Usage);
    };
    let revise = match command.to_str() {
        Some("revise-discovery-profile") => true,
        Some("explain-discovery-profile") => false,
        _ => return Err(Failure::Usage),
    };
    if config_flag != "--config"
        || library_flag != "--library"
        || (revise && revision_flag != "--expected-revision")
        || (!revise && revision_flag != "--revision")
    {
        return Err(Failure::Usage);
    }
    let library = LibraryId(number::<NonZeroI64>(library)?.get() as u128);
    let revision = number::<u64>(revision)?;
    if (revise && revision >= i64::MAX as u64)
        || (!revise && (revision == 0 || revision > i64::MAX as u64))
    {
        return Err(invalid());
    }
    if input_terminal {
        return Err(Failure::Content(NativeContentError::InputTerminal));
    }
    enum Input {
        Desired(DiscoveryProfileDesiredInput),
        Explanation(DiscoveryProfileExplanationInput),
    }
    let input = if revise {
        Input::Desired(DiscoveryProfileDesiredInput::from_reader(input).map_err(Failure::Content)?)
    } else {
        Input::Explanation(
            DiscoveryProfileExplanationInput::from_reader(input).map_err(Failure::Content)?,
        )
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match input {
        Input::Desired(input) => {
            let s = native::revise_discovery_profile(&config, library, revision, &input)
                .map_err(Failure::Profile)?;
            let d = s.discovery;
            let policy = fields(
                d.cadence.map(|c| c.interval_seconds),
                d.cadence.map(|c| c.catch_up),
                d.recurring_item_limit,
                d.initial_backfill,
                d.order,
            );
            let parent = s
                .parent
                .as_ref()
                .map_or_else(|| "none".to_owned(), |p| p.revision.to_string());
            writeln!(output,"discovery profile revised: schema {}, revision {}, parallelism {}, parent-revision {parent}, {policy}",s.schema_version,s.revision,inherited(s.parallelism)).map_err(|_|Failure::Output)
        }
        Input::Explanation(input) => {
            let s = native::explain_discovery_profile(&config, library, revision, &input)
                .map_err(Failure::Profile)?;
            let d = s.policy;
            let policy = fields(
                Some(d.cadence.interval_seconds),
                Some(d.cadence.catch_up),
                Some(d.recurring_item_limit),
                Some(d.initial_backfill),
                Some(d.order),
            );
            writeln!(output,"discovery profile explained: schema {}, revision {}, parallelism {}, parallelism-source {}, ceiling {}, {policy}, cadence-source {}, item-limit-source {}, backfill-source {}, order-source {}, depth {}, minimum-interval-seconds {}, maximum-recurring-items {}, maximum-backfill-admissions {}, maximum-recent-selection {}",s.snapshot.schema_version,s.snapshot.revision,s.parallelism.value,parallelism_source(&s.parallelism.source),s.parallelism.ceiling,discovery_source(&s.origins.cadence),discovery_source(&s.origins.recurring_item_limit),discovery_source(&s.origins.initial_backfill),discovery_source(&s.origins.order),s.lineage.len(),s.bounds.minimum_interval_seconds,s.bounds.max_recurring_items,s.bounds.max_backfill_admissions,s.bounds.max_recent_selection).map_err(|_|Failure::Output)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{io, path::Path};
    use taviolo_runtime::persistence::{
        StateAuthority,
        local_authority::{ProvisioningKey, provision_local_scope},
    };
    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("rejected syntax and terminal input must not read");
        }
    }
    fn arguments(
        command: &str,
        config: &Path,
        library: LibraryId,
        flag: &str,
        revision: &str,
    ) -> Vec<OsString> {
        vec![
            command.into(),
            "--config".into(),
            config.into(),
            "--library".into(),
            library.0.to_string().into(),
            flag.into(),
            revision.into(),
        ]
    }
    #[test]
    fn profile_scalar_grammar_and_terminal_refusals_precede_configuration_and_input() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing-profile-config.json");
        assert!(matches!(
            execute(
                &arguments(
                    "explain-discovery-profile",
                    &missing,
                    LibraryId(1),
                    "--revision",
                    "0"
                ),
                &mut Vec::new(),
                NoRead,
                false
            ),
            Err(Failure::Content(NativeContentError::InvalidInput))
        ));
        assert!(matches!(
            execute(
                &arguments(
                    "revise-discovery-profile",
                    &missing,
                    LibraryId(1),
                    "--expected-revision",
                    "9223372036854775807"
                ),
                &mut Vec::new(),
                NoRead,
                false
            ),
            Err(Failure::Content(NativeContentError::InvalidInput))
        ));
        assert!(matches!(
            execute(
                &arguments(
                    "explain-discovery-profile",
                    &missing,
                    LibraryId(1),
                    "--revision",
                    "1"
                ),
                &mut Vec::new(),
                NoRead,
                true
            ),
            Err(Failure::Content(NativeContentError::InputTerminal))
        ));
        let mut extra = arguments(
            "explain-discovery-profile",
            &missing,
            LibraryId(1),
            "--revision",
            "1",
        );
        extra.push("--extra".into());
        assert!(matches!(
            execute(&extra, &mut Vec::new(), NoRead, false),
            Err(Failure::Usage)
        ));
        assert!(!missing.exists());
    }
    #[test]
    fn rejected_profile_output_observes_acknowledged_close_and_original_retry_survives_later_edit()
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("profile-output-boundary").unwrap(),
        )
        .unwrap();
        let config = dir.path().join("operator.json");
        std::fs::write(
            &config,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":8}),
            )
            .unwrap(),
        )
        .unwrap();
        struct Reject<'a>(&'a Path);
        impl Write for Reject<'_> {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                let _exclusive = StateAuthority::try_acquire(self.0)
                    .expect("profile owner must be acknowledged closed before output");
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let original = br#"{"key":"private-profile","parallelism":2,"discovery":{}}"#;
        let first = arguments(
            "revise-discovery-profile",
            &config,
            scope.library,
            "--expected-revision",
            "0",
        );
        assert!(matches!(
            execute(&first, &mut Reject(&root), original.as_slice(), false),
            Err(Failure::Output)
        ));
        let later = arguments(
            "revise-discovery-profile",
            &config,
            scope.library,
            "--expected-revision",
            "1",
        );
        execute(
            &later,
            &mut Vec::new(),
            br#"{"key":"private-profile","parallelism":3}"#.as_slice(),
            false,
        )
        .unwrap_or_else(|_| panic!("later profile revision must succeed"));
        let mut out = Vec::new();
        execute(&first, &mut out, original.as_slice(), false)
            .unwrap_or_else(|_| panic!("original profile retry must recover revision one"));
        let out = String::from_utf8(out).unwrap();
        assert!(out.starts_with("discovery profile revised: schema 3, revision 1, parallelism 2,"));
        assert!(!out.contains("private-profile"));
    }
}
