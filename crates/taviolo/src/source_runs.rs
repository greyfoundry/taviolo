use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::Write,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, NativeContentError},
    persistence::{
        acquisitions::{
            FeedRunMode, JobState, Opds2RunMode, Opds12RunMode, RecurringFeedRunId,
            RecurringFeedRunRecord, RecurringOpds2RunId, RecurringOpds2RunRecord,
            RecurringOpds12RunId, RecurringOpds12RunRecord,
        },
        local_authority::ProvisionedScope,
    },
};
#[derive(Clone, Copy)]
enum Family {
    Feed,
    Opds2,
    Opds12,
}
fn command(value: &OsStr) -> Option<(Family, bool)> {
    Some(match value.to_str()? {
        "inspect-feed-source-run" => (Family::Feed, false),
        "inspect-feed-source-run-observation" => (Family::Feed, true),
        "inspect-opds2-source-run" => (Family::Opds2, false),
        "inspect-opds2-source-run-observation" => (Family::Opds2, true),
        "inspect-opds12-source-run" => (Family::Opds12, false),
        "inspect-opds12-source-run-observation" => (Family::Opds12, true),
        _ => return None,
    })
}
pub(super) fn recognizes(value: &OsStr) -> bool {
    command(value).is_some()
}
fn invalid() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn number(value: &OsStr) -> Result<u64, Failure> {
    let n = decimal::<u64>(value)?;
    if n == 0 || n > i64::MAX as u64 {
        return Err(invalid());
    }
    Ok(n)
}
fn failed_output() -> Failure {
    Failure::Content(NativeContentError::Output)
}
fn state_summary(state: JobState) -> String {
    match state {
        JobState::Ready { not_before } => format!("ready, not-before {not_before}"),
        JobState::Running => "running".into(),
        JobState::Cancelling => "cancelling".into(),
        JobState::Reconciling { cancel_requested } => {
            format!("reconciling, cancel-requested {cancel_requested}")
        }
        JobState::Completed => "completed".into(),
        JobState::Cancelled => "cancelled".into(),
        JobState::Failed => "failed".into(),
    }
}
struct Summary {
    run: u64,
    mode: &'static str,
    source: u64,
    configuration_revision: u64,
    schedule: u64,
    schedule_revision: u64,
    tick: u64,
    scheduled_for: i64,
    cycle: u64,
    interest: u64,
    interest_revision: u64,
    attempts: u32,
    max_attempts: u32,
    state: JobState,
    recorded_at: i64,
}
fn feed_summary(s: RecurringFeedRunRecord) -> Summary {
    Summary {
        run: s.id.get(),
        mode: match s.mode {
            FeedRunMode::Observe => "observe",
            FeedRunMode::PendingDrain => "pending-drain",
        },
        source: s.configuration.reference.source.get(),
        configuration_revision: s.configuration.reference.revision.get(),
        schedule: s.trigger.occurrence.reference.schedule.get(),
        schedule_revision: s.trigger.occurrence.reference.revision.get(),
        tick: s.trigger.occurrence.tick,
        scheduled_for: s.trigger.occurrence.scheduled_for,
        cycle: s.trigger.cycle.id.get(),
        interest: s.policy.interest.interest.id.get(),
        interest_revision: s.policy.interest.revision,
        attempts: s.attempts,
        max_attempts: s.max_attempts.get(),
        state: s.state,
        recorded_at: s.recorded_at,
    }
}
fn opds2_summary(s: RecurringOpds2RunRecord) -> Summary {
    Summary {
        run: s.id.get(),
        mode: match s.mode {
            Opds2RunMode::Observe => "observe",
            Opds2RunMode::PendingDrain => "pending-drain",
        },
        source: s.configuration.reference.source.get(),
        configuration_revision: s.configuration.reference.revision.get(),
        schedule: s.trigger.occurrence.reference.schedule.get(),
        schedule_revision: s.trigger.occurrence.reference.revision.get(),
        tick: s.trigger.occurrence.tick,
        scheduled_for: s.trigger.occurrence.scheduled_for,
        cycle: s.trigger.cycle.id.get(),
        interest: s.policy.interest.interest.id.get(),
        interest_revision: s.policy.interest.revision,
        attempts: s.attempts,
        max_attempts: s.max_attempts.get(),
        state: s.state,
        recorded_at: s.recorded_at,
    }
}
fn opds12_summary(s: RecurringOpds12RunRecord) -> Summary {
    Summary {
        run: s.id.get(),
        mode: match s.mode {
            Opds12RunMode::Observe => "observe",
            Opds12RunMode::PendingDrain => "pending-drain",
        },
        source: s.configuration.reference.source.get(),
        configuration_revision: s.configuration.reference.revision.get(),
        schedule: s.trigger.occurrence.reference.schedule.get(),
        schedule_revision: s.trigger.occurrence.reference.revision.get(),
        tick: s.trigger.occurrence.tick,
        scheduled_for: s.trigger.occurrence.scheduled_for,
        cycle: s.trigger.cycle.id.get(),
        interest: s.policy.interest.interest.id.get(),
        interest_revision: s.policy.interest.revision,
        attempts: s.attempts,
        max_attempts: s.max_attempts.get(),
        state: s.state,
        recorded_at: s.recorded_at,
    }
}
fn write_run(
    output: &mut impl Write,
    family: &str,
    operation: &str,
    s: Option<Summary>,
) -> Result<(), Failure> {
    let Some(s) = s else {
        return writeln!(output, "{family} source run {operation}: found false")
            .map_err(|_| failed_output());
    };
    writeln!(output,"{family} source run {operation}: run {}, mode {}, source {}, configuration-revision {}, schedule {}, schedule-revision {}, tick {}, scheduled-for {}, cycle {}, interest {}, interest-revision {}, attempts {}, max-attempts {}, state {}, recorded-at {}",s.run,s.mode,s.source,s.configuration_revision,s.schedule,s.schedule_revision,s.tick,s.scheduled_for,s.cycle,s.interest,s.interest_revision,s.attempts,s.max_attempts,state_summary(s.state),s.recorded_at).map_err(|_|failed_output())
}
fn write_observation(
    output: &mut impl Write,
    family: &str,
    s: Option<(Summary, u32, u64, u16, u8, i64)>,
) -> Result<(), Failure> {
    let Some((run, generation, bytes, status, redirects, at)) = s else {
        return write_run(output, family, "observation", None);
    };
    write_run(output, family, "observation", Some(run))?;
    writeln!(output,"original bounded document receipt: generation {generation}, bytes {bytes}, status {status}, redirects {redirects}, observed-at {at}").map_err(|_|failed_output())
}
pub(super) fn execute(arguments: &[OsString], output: &mut impl Write) -> Result<(), Failure> {
    let [
        cmd,
        config_flag,
        path,
        principal_flag,
        principal,
        library_flag,
        library,
        run_flag,
        run,
    ] = arguments
    else {
        return Err(Failure::Usage);
    };
    let (family, observation) = command(cmd).ok_or(Failure::Usage)?;
    if config_flag != "--config"
        || principal_flag != "--principal"
        || library_flag != "--library"
        || run_flag != "--run"
    {
        return Err(Failure::Usage);
    }
    let scope = ProvisionedScope {
        principal: PrincipalId(u128::from(number(principal)?)),
        library: LibraryId(u128::from(number(library)?)),
    };
    let run = number(run)?;
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match (family, observation) {
        (Family::Feed, false) => {
            let id = RecurringFeedRunId::from_u64(run).map_err(|_| invalid())?;
            let s =
                native::inspect_recurring_feed_run(&config, scope, id).map_err(Failure::Content)?;
            write_run(output, "feed", "metadata", s.map(feed_summary))
        }
        (Family::Feed, true) => {
            let id = RecurringFeedRunId::from_u64(run).map_err(|_| invalid())?;
            let s = native::inspect_recurring_feed_run_observation(&config, scope, id)
                .map_err(Failure::Content)?;
            write_observation(
                output,
                "feed",
                s.map(|s| {
                    (
                        feed_summary(s.run),
                        s.generation.get(),
                        s.http.byte_length,
                        s.http.status,
                        s.http.redirects,
                        s.recorded_at,
                    )
                }),
            )
        }
        (Family::Opds2, false) => {
            let id = RecurringOpds2RunId::from_u64(run).map_err(|_| invalid())?;
            let s = native::inspect_recurring_opds2_run(&config, scope, id)
                .map_err(Failure::Content)?;
            write_run(output, "opds2", "metadata", s.map(opds2_summary))
        }
        (Family::Opds2, true) => {
            let id = RecurringOpds2RunId::from_u64(run).map_err(|_| invalid())?;
            let s = native::inspect_recurring_opds2_run_observation(&config, scope, id)
                .map_err(Failure::Content)?;
            write_observation(
                output,
                "opds2",
                s.map(|s| {
                    (
                        opds2_summary(s.run),
                        s.generation.get(),
                        s.http.byte_length,
                        s.http.status,
                        s.http.redirects,
                        s.recorded_at,
                    )
                }),
            )
        }
        (Family::Opds12, false) => {
            let id = RecurringOpds12RunId::from_u64(run).map_err(|_| invalid())?;
            let s = native::inspect_recurring_opds12_run(&config, scope, id)
                .map_err(Failure::Content)?;
            write_run(output, "opds12", "metadata", s.map(opds12_summary))
        }
        (Family::Opds12, true) => {
            let id = RecurringOpds12RunId::from_u64(run).map_err(|_| invalid())?;
            let s = native::inspect_recurring_opds12_run_observation(&config, scope, id)
                .map_err(Failure::Content)?;
            write_observation(
                output,
                "opds12",
                s.map(|s| {
                    (
                        opds12_summary(s.run),
                        s.generation.get(),
                        s.http.byte_length,
                        s.http.status,
                        s.http.redirects,
                        s.recorded_at,
                    )
                }),
            )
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
    fn args(command: &str, path: &Path) -> Vec<OsString> {
        vec![
            command.into(),
            "--config".into(),
            path.into(),
            "--principal".into(),
            "1".into(),
            "--library".into(),
            "1".into(),
            "--run".into(),
            "1".into(),
        ]
    }
    #[test]
    fn six_read_only_run_commands_require_exact_grammar_before_loading_configuration() {
        for family in ["feed", "opds2", "opds12"] {
            for suffix in ["", "-observation"] {
                let command = format!("inspect-{family}-source-run{suffix}");
                assert!(recognizes(OsStr::new(&command)));
                let valid = args(&command, Path::new("owned-missing-run-config.json"));
                assert!(matches!(
                    execute(&valid, &mut Vec::new()),
                    Err(Failure::Configuration(_))
                ));
                for index in [4, 6, 8] {
                    for value in [
                        "0",
                        "01",
                        "-1",
                        "9223372036854775808",
                        "private-invalid-handle",
                    ] {
                        let mut a = valid.clone();
                        a[index] = value.into();
                        assert!(!matches!(
                            execute(&a, &mut Vec::new()),
                            Err(Failure::Configuration(_))
                        ));
                    }
                }
                for index in [1, 3, 5, 7] {
                    let mut a = valid.clone();
                    a[index] = "--unexpected".into();
                    assert!(matches!(execute(&a, &mut Vec::new()), Err(Failure::Usage)));
                }
                let mut extra = valid;
                extra.push("--unexpected".into());
                assert!(matches!(
                    execute(&extra, &mut Vec::new()),
                    Err(Failure::Usage)
                ));
            }
        }
    }
    #[test]
    fn run_metadata_output_only_follows_acknowledged_owner_close() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("read-run-output").unwrap())
                .unwrap();
        let config = directory.path().join("operator.json");
        std::fs::write(
            &config,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":8}),
            )
            .unwrap(),
        )
        .unwrap();
        native::set_download_grant(&BootstrapConfig::from_file(&config).unwrap(), scope, true)
            .unwrap();
        struct Reject<'a>(&'a Path);
        impl Write for Reject<'_> {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                let _closed = StateAuthority::try_acquire(self.0)
                    .expect("run owner must acknowledge close before output");
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for family in ["feed", "opds2", "opds12"] {
            for suffix in ["", "-observation"] {
                let mut a = args(&format!("inspect-{family}-source-run{suffix}"), &config);
                a[4] = scope.principal.0.to_string().into();
                a[6] = scope.library.0.to_string().into();
                assert!(matches!(
                    execute(&a, &mut Reject(&root)),
                    Err(Failure::Content(NativeContentError::Output))
                ));
                let mut retry = Vec::new();
                execute(&a, &mut retry).unwrap_or_else(|_| panic!("read-only retry succeeds"));
                assert!(String::from_utf8(retry).unwrap().contains("found false"));
            }
        }
    }
    #[test]
    fn lifecycle_summary_preserves_due_time_and_reconciliation_uncertainty() {
        for (state, expected) in [
            (JobState::Ready { not_before: 123 }, "ready, not-before 123"),
            (JobState::Running, "running"),
            (JobState::Cancelling, "cancelling"),
            (
                JobState::Reconciling {
                    cancel_requested: false,
                },
                "reconciling, cancel-requested false",
            ),
            (
                JobState::Reconciling {
                    cancel_requested: true,
                },
                "reconciling, cancel-requested true",
            ),
            (JobState::Completed, "completed"),
            (JobState::Cancelled, "cancelled"),
            (JobState::Failed, "failed"),
        ] {
            assert_eq!(state_summary(state), expected);
        }
    }
}
