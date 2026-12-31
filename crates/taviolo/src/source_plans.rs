use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, NativeContentError, SourceRunMode, SourceRunPlanInput},
    persistence::{
        acquisitions::{
            FeedRunAdapter, FeedRunMode, IntervalScheduleId, Opds2RunAdapter, Opds2RunMode,
            Opds12RunAdapter, Opds12RunMode, RecurringFeedRunPlanned, RecurringOpds2RunPlanned,
            RecurringOpds12RunPlanned,
        },
        local_authority::ProvisionedScope,
        recurring_interests::RecurringInterestId,
    },
};
#[derive(Clone, Copy)]
enum Family {
    Feed,
    Opds2,
    Opds12,
}
#[derive(Clone, Copy)]
enum Operation {
    Bind,
    Inspect,
    Plan,
}
fn command(value: &OsStr) -> Option<(Family, Operation)> {
    Some(match value.to_str()? {
        "bind-feed-source-schedule" => (Family::Feed, Operation::Bind),
        "inspect-feed-source-schedule" => (Family::Feed, Operation::Inspect),
        "plan-next-feed-source-run" => (Family::Feed, Operation::Plan),
        "bind-opds2-source-schedule" => (Family::Opds2, Operation::Bind),
        "inspect-opds2-source-schedule" => (Family::Opds2, Operation::Inspect),
        "plan-next-opds2-source-run" => (Family::Opds2, Operation::Plan),
        "bind-opds12-source-schedule" => (Family::Opds12, Operation::Bind),
        "inspect-opds12-source-schedule" => (Family::Opds12, Operation::Inspect),
        "plan-next-opds12-source-run" => (Family::Opds12, Operation::Plan),
        _ => return None,
    })
}
pub(super) fn recognizes(value: &OsStr) -> bool {
    command(value).is_some()
}
fn invalid() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn failed_output() -> Failure {
    Failure::Content(NativeContentError::Output)
}
fn number(value: &OsStr) -> Result<u64, Failure> {
    let n = decimal::<u64>(value)?;
    if n == 0 || n > i64::MAX as u64 {
        return Err(invalid());
    }
    Ok(n)
}
fn binding_line(
    output: &mut impl Write,
    family: &str,
    record: Option<(u64, u64, u64, i64)>,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    let Some((interest, schedule, source, at)) = record else {
        return writeln!(output, "{family} source schedule observed: found false")
            .map_err(|_| failed_output());
    };
    let verb = if replayed.is_some() {
        "bound"
    } else {
        "observed"
    };
    write!(output,"{family} source schedule {verb}: interest {interest}, schedule {schedule}, source {source}, recorded-at {at}").map_err(|_|failed_output())?;
    if let Some(replayed) = replayed {
        write!(output, ", replayed {replayed}").map_err(|_| failed_output())?;
    }
    writeln!(output).map_err(|_| failed_output())
}
fn feed_plan_line(
    output: &mut impl Write,
    plan: Option<RecurringFeedRunPlanned>,
) -> Result<(), Failure> {
    let Some(plan) = plan else {
        return writeln!(output, "feed source run planned: due false").map_err(|_| failed_output());
    };
    let r = plan.record;
    let mode = match r.mode {
        FeedRunMode::Observe => "observe",
        FeedRunMode::PendingDrain => "pending-drain",
    };
    let adapter = match r.adapter {
        FeedRunAdapter::RssAtomV1 => "rss-atom-v1",
    };
    let alias = r.policy.binding.alias.map_or_else(
        || "alias none".to_owned(),
        |a| {
            format!(
                "alias {}, alias-revision {}",
                a.alias.get(),
                a.revision.get()
            )
        },
    );
    writeln!(output,"feed source run planned: run {}, mode {mode}, adapter {adapter}, replayed {}, source {}, configuration-revision {}, schedule {}, schedule-revision {}, tick {}, scheduled-for {}, observed-at {}, skipped-due {}, cycle {}, interest {}, interest-revision {}, {alias}, parallelism {}, ceiling {}, item-limit {}, attempts {}, max-attempts {}, state {:?}, current-cycle-admitted {}, recorded-at {}",r.id.get(),plan.replayed,r.configuration.reference.source.get(),r.configuration.reference.revision.get(),r.trigger.occurrence.reference.schedule.get(),r.trigger.occurrence.reference.revision.get(),r.trigger.occurrence.tick,r.trigger.occurrence.scheduled_for,r.trigger.observed_at,r.trigger.skipped_due,r.trigger.cycle.id.get(),r.policy.interest.interest.id.get(),r.policy.interest.revision,r.policy.explanation.parallelism.value.get(),r.policy.explanation.parallelism.ceiling.get(),r.trigger.cycle.item_limit.get(),r.attempts,r.max_attempts.get(),r.state,r.trigger.cycle.admitted,r.recorded_at).map_err(|_|failed_output())
}
fn opds2_plan_line(
    output: &mut impl Write,
    plan: Option<RecurringOpds2RunPlanned>,
) -> Result<(), Failure> {
    let Some(plan) = plan else {
        return writeln!(output, "opds2 source run planned: due false")
            .map_err(|_| failed_output());
    };
    let r = plan.record;
    let mode = match r.mode {
        Opds2RunMode::Observe => "observe",
        Opds2RunMode::PendingDrain => "pending-drain",
    };
    let adapter = match r.adapter {
        Opds2RunAdapter::Opds2V1 => "opds2-v1",
    };
    let alias = r.policy.binding.alias.map_or_else(
        || "alias none".to_owned(),
        |a| {
            format!(
                "alias {}, alias-revision {}",
                a.alias.get(),
                a.revision.get()
            )
        },
    );
    writeln!(output,"opds2 source run planned: run {}, mode {mode}, adapter {adapter}, replayed {}, source {}, configuration-revision {}, schedule {}, schedule-revision {}, tick {}, scheduled-for {}, observed-at {}, skipped-due {}, cycle {}, interest {}, interest-revision {}, {alias}, parallelism {}, ceiling {}, item-limit {}, attempts {}, max-attempts {}, state {:?}, current-cycle-admitted {}, recorded-at {}",r.id.get(),plan.replayed,r.configuration.reference.source.get(),r.configuration.reference.revision.get(),r.trigger.occurrence.reference.schedule.get(),r.trigger.occurrence.reference.revision.get(),r.trigger.occurrence.tick,r.trigger.occurrence.scheduled_for,r.trigger.observed_at,r.trigger.skipped_due,r.trigger.cycle.id.get(),r.policy.interest.interest.id.get(),r.policy.interest.revision,r.policy.explanation.parallelism.value.get(),r.policy.explanation.parallelism.ceiling.get(),r.trigger.cycle.item_limit.get(),r.attempts,r.max_attempts.get(),r.state,r.trigger.cycle.admitted,r.recorded_at).map_err(|_|failed_output())
}
fn opds12_plan_line(
    output: &mut impl Write,
    plan: Option<RecurringOpds12RunPlanned>,
) -> Result<(), Failure> {
    let Some(plan) = plan else {
        return writeln!(output, "opds12 source run planned: due false")
            .map_err(|_| failed_output());
    };
    let r = plan.record;
    let mode = match r.mode {
        Opds12RunMode::Observe => "observe",
        Opds12RunMode::PendingDrain => "pending-drain",
    };
    let adapter = match r.adapter {
        Opds12RunAdapter::Opds12V1 => "opds12-v1",
    };
    let alias = r.policy.binding.alias.map_or_else(
        || "alias none".to_owned(),
        |a| {
            format!(
                "alias {}, alias-revision {}",
                a.alias.get(),
                a.revision.get()
            )
        },
    );
    writeln!(output,"opds12 source run planned: run {}, mode {mode}, adapter {adapter}, replayed {}, source {}, configuration-revision {}, schedule {}, schedule-revision {}, tick {}, scheduled-for {}, observed-at {}, skipped-due {}, cycle {}, interest {}, interest-revision {}, {alias}, parallelism {}, ceiling {}, item-limit {}, attempts {}, max-attempts {}, state {:?}, current-cycle-admitted {}, recorded-at {}",r.id.get(),plan.replayed,r.configuration.reference.source.get(),r.configuration.reference.revision.get(),r.trigger.occurrence.reference.schedule.get(),r.trigger.occurrence.reference.revision.get(),r.trigger.occurrence.tick,r.trigger.occurrence.scheduled_for,r.trigger.observed_at,r.trigger.skipped_due,r.trigger.cycle.id.get(),r.policy.interest.interest.id.get(),r.policy.interest.revision,r.policy.explanation.parallelism.value.get(),r.policy.explanation.parallelism.ceiling.get(),r.trigger.cycle.item_limit.get(),r.attempts,r.max_attempts.get(),r.state,r.trigger.cycle.admitted,r.recorded_at).map_err(|_|failed_output())
}
pub(super) fn execute(
    arguments: &[OsString],
    output: &mut impl Write,
    input: impl Read,
    input_terminal: bool,
) -> Result<(), Failure> {
    let [
        cmd,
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
    let (family, operation) = command(cmd).ok_or(Failure::Usage)?;
    if config_flag != "--config" || principal_flag != "--principal" || library_flag != "--library" {
        return Err(Failure::Usage);
    }
    let scope = ProvisionedScope {
        principal: PrincipalId(u128::from(number(principal)?)),
        library: LibraryId(u128::from(number(library)?)),
    };
    enum Selection {
        Bind(RecurringInterestId, IntervalScheduleId),
        Inspect(RecurringInterestId),
        Plan(SourceRunMode),
    }
    let selection = match (operation, tail) {
        (Operation::Bind, [interest_flag, interest, schedule_flag, schedule])
            if interest_flag == "--interest" && schedule_flag == "--schedule" =>
        {
            Selection::Bind(
                RecurringInterestId::from_u64(number(interest)?).map_err(|_| invalid())?,
                IntervalScheduleId::from_u64(number(schedule)?).map_err(|_| invalid())?,
            )
        }
        (Operation::Inspect, [interest_flag, interest]) if interest_flag == "--interest" => {
            Selection::Inspect(
                RecurringInterestId::from_u64(number(interest)?).map_err(|_| invalid())?,
            )
        }
        (Operation::Plan, [mode_flag, mode]) if mode_flag == "--mode" => {
            Selection::Plan(match mode.to_str() {
                Some("observe") => SourceRunMode::Observe,
                Some("pending-drain") => SourceRunMode::PendingDrain,
                _ => return Err(Failure::Usage),
            })
        }
        _ => return Err(Failure::Usage),
    };
    let desired = if matches!(selection, Selection::Plan(_)) {
        if input_terminal {
            return Err(Failure::Content(NativeContentError::InputTerminal));
        }
        Some(SourceRunPlanInput::from_reader(input).map_err(Failure::Content)?)
    } else {
        None
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match (family, selection) {
        (Family::Feed, Selection::Bind(interest, schedule)) => {
            let saved = native::bind_recurring_feed_schedule(&config, scope, interest, schedule)
                .map_err(Failure::Content)?;
            let b = saved.binding;
            binding_line(
                output,
                "feed",
                Some((
                    b.interest.get(),
                    b.schedule.get(),
                    b.source.get(),
                    b.recorded_at,
                )),
                Some(saved.replayed),
            )
        }
        (Family::Feed, Selection::Inspect(interest)) => {
            let b = native::inspect_recurring_feed_schedule(&config, scope, interest)
                .map_err(Failure::Content)?;
            binding_line(
                output,
                "feed",
                b.map(|b| {
                    (
                        b.interest.get(),
                        b.schedule.get(),
                        b.source.get(),
                        b.recorded_at,
                    )
                }),
                None,
            )
        }
        (Family::Feed, Selection::Plan(mode)) => {
            let desired = desired.as_ref().ok_or_else(invalid)?;
            let plan = native::plan_next_recurring_feed_run(&config, scope, mode, desired)
                .map_err(Failure::Content)?;
            feed_plan_line(output, plan)
        }
        (Family::Opds2, Selection::Bind(interest, schedule)) => {
            let saved = native::bind_recurring_opds2_schedule(&config, scope, interest, schedule)
                .map_err(Failure::Content)?;
            let b = saved.binding;
            binding_line(
                output,
                "opds2",
                Some((
                    b.interest.get(),
                    b.schedule.get(),
                    b.source.get(),
                    b.recorded_at,
                )),
                Some(saved.replayed),
            )
        }
        (Family::Opds2, Selection::Inspect(interest)) => {
            let b = native::inspect_recurring_opds2_schedule(&config, scope, interest)
                .map_err(Failure::Content)?;
            binding_line(
                output,
                "opds2",
                b.map(|b| {
                    (
                        b.interest.get(),
                        b.schedule.get(),
                        b.source.get(),
                        b.recorded_at,
                    )
                }),
                None,
            )
        }
        (Family::Opds2, Selection::Plan(mode)) => {
            let desired = desired.as_ref().ok_or_else(invalid)?;
            let plan = native::plan_next_recurring_opds2_run(&config, scope, mode, desired)
                .map_err(Failure::Content)?;
            opds2_plan_line(output, plan)
        }
        (Family::Opds12, Selection::Bind(interest, schedule)) => {
            let saved = native::bind_recurring_opds12_schedule(&config, scope, interest, schedule)
                .map_err(Failure::Content)?;
            let b = saved.binding;
            binding_line(
                output,
                "opds12",
                Some((
                    b.interest.get(),
                    b.schedule.get(),
                    b.source.get(),
                    b.recorded_at,
                )),
                Some(saved.replayed),
            )
        }
        (Family::Opds12, Selection::Inspect(interest)) => {
            let b = native::inspect_recurring_opds12_schedule(&config, scope, interest)
                .map_err(Failure::Content)?;
            binding_line(
                output,
                "opds12",
                b.map(|b| {
                    (
                        b.interest.get(),
                        b.schedule.get(),
                        b.source.get(),
                        b.recorded_at,
                    )
                }),
                None,
            )
        }
        (Family::Opds12, Selection::Plan(mode)) => {
            let desired = desired.as_ref().ok_or_else(invalid)?;
            let plan = native::plan_next_recurring_opds12_run(&config, scope, mode, desired)
                .map_err(Failure::Content)?;
            opds12_plan_line(output, plan)
        }
    }
}
#[cfg(test)]
#[path = "../tests/support/source_plan_fixture.rs"]
mod test_fixture;
#[cfg(test)]
mod tests {
    use super::*;
    use std::{io, path::Path};
    use taviolo_runtime::persistence::StateAuthority;
    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("scalar metadata and invalid syntax must not consume stdin")
        }
    }
    fn args(command: &str, path: &Path, principal: u128, library: u128) -> Vec<OsString> {
        vec![
            command.into(),
            "--config".into(),
            path.into(),
            "--principal".into(),
            principal.to_string().into(),
            "--library".into(),
            library.to_string().into(),
        ]
    }
    #[test]
    fn source_plan_binding_and_mode_grammar_precede_input_and_configuration() {
        let missing = Path::new("owned-missing-source-plan.json");
        for family in ["feed", "opds2", "opds12"] {
            for (verb, noun, tail, plan) in [
                (
                    "bind",
                    "source-schedule",
                    vec!["--interest", "1", "--schedule", "1"],
                    false,
                ),
                ("inspect", "source-schedule", vec!["--interest", "1"], false),
                ("plan-next", "source-run", vec!["--mode", "observe"], true),
                (
                    "plan-next",
                    "source-run",
                    vec!["--mode", "pending-drain"],
                    true,
                ),
            ] {
                let name = format!("{verb}-{family}-{noun}");
                assert!(recognizes(OsStr::new(&name)));
                let mut valid = args(&name, missing, 1, 1);
                valid.extend(tail.iter().map(OsString::from));
                let result = execute(&valid, &mut Vec::new(), NoRead, true);
                if plan {
                    assert!(matches!(
                        result,
                        Err(Failure::Content(NativeContentError::InputTerminal))
                    ));
                } else {
                    assert!(matches!(result, Err(Failure::Configuration(_))));
                }
                for index in [4, 6] {
                    for value in ["0", "01", "-1", "9223372036854775808"] {
                        let mut a = valid.clone();
                        a[index] = value.into();
                        assert!(!matches!(
                            execute(&a, &mut Vec::new(), NoRead, false),
                            Err(Failure::Configuration(_))
                        ));
                    }
                }
                if plan {
                    for mode in ["", "latest", "run", "true"] {
                        let mut a = valid.clone();
                        a[8] = mode.into();
                        assert!(matches!(
                            execute(&a, &mut Vec::new(), NoRead, false),
                            Err(Failure::Usage)
                        ));
                    }
                } else {
                    for index in if tail.len() == 4 {
                        vec![8, 10]
                    } else {
                        vec![8]
                    } {
                        for value in ["0", "01", "-1", "9223372036854775808"] {
                            let mut a = valid.clone();
                            a[index] = value.into();
                            assert!(!matches!(
                                execute(&a, &mut Vec::new(), NoRead, false),
                                Err(Failure::Configuration(_))
                            ));
                        }
                    }
                }
                let mut extra = valid;
                extra.push("--unexpected".into());
                assert!(matches!(
                    execute(&extra, &mut Vec::new(), NoRead, false),
                    Err(Failure::Usage)
                ));
            }
        }
    }
    #[test]
    fn rejected_binding_and_both_plan_mode_outputs_follow_acknowledged_close_and_recover_originals()
    {
        struct Reject<'a>(&'a Path);
        impl Write for Reject<'_> {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                let _closed = StateAuthority::try_acquire(self.0)
                    .expect("binding or plan owner must close before output");
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for family in ["feed", "opds2", "opds12"] {
            let f = test_fixture::Fixture::new(family);
            let mut bind = args(
                &format!("bind-{family}-source-schedule"),
                &f.path,
                f.scope.principal.0,
                f.scope.library.0,
            );
            bind.extend([
                "--interest".into(),
                f.interest.to_string().into(),
                "--schedule".into(),
                f.schedule.schedule.get().to_string().into(),
            ]);
            assert!(matches!(
                execute(&bind, &mut Reject(&f.root), NoRead, false),
                Err(Failure::Content(NativeContentError::Output))
            ));
            let mut output = Vec::new();
            execute(&bind, &mut output, NoRead, false)
                .unwrap_or_else(|_| panic!("binding replay succeeds"));
            assert!(String::from_utf8(output).unwrap().contains("replayed true"));
            let mut inspect = args(
                &format!("inspect-{family}-source-schedule"),
                &f.path,
                f.scope.principal.0,
                f.scope.library.0,
            );
            inspect.extend(["--interest".into(), f.interest.to_string().into()]);
            assert!(matches!(
                execute(&inspect, &mut Reject(&f.root), NoRead, false),
                Err(Failure::Content(NativeContentError::Output))
            ));
            for (mode, cutoff, previous) in
                [("observe", 100, None), ("pending-drain", 160, Some(0))]
            {
                let mut plan = args(
                    &format!("plan-next-{family}-source-run"),
                    &f.path,
                    f.scope.principal.0,
                    f.scope.library.0,
                );
                plan.extend(["--mode".into(), mode.into()]);
                let body = f.recipe(cutoff, previous, 1).to_string();
                assert!(matches!(
                    execute(&plan, &mut Reject(&f.root), body.as_bytes(), false),
                    Err(Failure::Content(NativeContentError::Output))
                ));
                let mut output = Vec::new();
                execute(&plan, &mut output, body.as_bytes(), false)
                    .unwrap_or_else(|_| panic!("original plan replay succeeds"));
                let text = String::from_utf8(output).unwrap();
                assert!(text.contains("replayed true") && text.contains(&format!("mode {mode}")));
            }
        }
    }
}
