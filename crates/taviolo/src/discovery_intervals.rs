use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::{NonZeroI64, NonZeroU32, NonZeroU64},
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, IntervalScheduleNameInput, NativeContentError},
    persistence::{
        acquisitions::{
            IntervalCatchUp, IntervalCycleReceipt, IntervalPolicy, IntervalScheduleId,
            IntervalSchedulePosition, IntervalScheduleRecord, IntervalScheduleRef,
        },
        local_authority::ProvisionedScope,
    },
};
pub(super) fn recognizes(command: &OsStr) -> bool {
    matches!(
        command.to_str(),
        Some("revise-interval-schedule" | "inspect-interval-schedule" | "plan-next-interval-cycle")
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
        policy: IntervalPolicy,
    },
    Inspect(IntervalScheduleRef),
    Plan {
        reference: IntervalScheduleRef,
        previous: Option<IntervalSchedulePosition>,
        cutoff: i64,
    },
}
fn tick(value: Option<IntervalSchedulePosition>) -> String {
    value.map_or_else(|| "none".to_owned(), |p| p.tick.to_string())
}
fn schedule_line(
    output: &mut impl Write,
    schedule: IntervalScheduleRecord,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    let verb = if replayed.is_some() {
        "saved"
    } else {
        "observed"
    };
    let suffix = replayed.map_or_else(String::new, |v| format!(", replayed {v}"));
    let catch_up = match schedule.policy.catch_up() {
        IntervalCatchUp::All => "all",
        IntervalCatchUp::Latest => "latest",
    };
    writeln!(output,"interval schedule {verb}: schedule {}, revision {}, anchor {}, seconds {}, catch-up {catch_up}, item-limit {}, last-tick {}, current {}{suffix}",schedule.reference.schedule.get(),schedule.reference.revision,schedule.policy.anchor(),schedule.policy.seconds(),schedule.policy.item_limit(),tick(schedule.last),schedule.current).map_err(|_|Failure::Content(NativeContentError::Output))
}
fn cycle_line(output: &mut impl Write, receipt: IntervalCycleReceipt) -> Result<(), Failure> {
    writeln!(output,"interval cycle saved: schedule {}, revision {}, tick {}, scheduled-for {}, observed-at {}, previous-tick {}, skipped-due {}, cycle {}, limit {}, admitted {}, closed {}, replayed {}",receipt.occurrence.reference.schedule.get(),receipt.occurrence.reference.revision,receipt.occurrence.tick,receipt.occurrence.scheduled_for,receipt.observed_at,tick(receipt.previous),receipt.skipped_due,receipt.cycle.id.get(),receipt.cycle.item_limit,receipt.cycle.admitted,receipt.cycle.closed,receipt.replayed).map_err(|_|Failure::Content(NativeContentError::Output))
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
        Some("revise-interval-schedule") => {
            let [
                expected_flag,
                expected,
                anchor_flag,
                anchor,
                seconds_flag,
                seconds,
                catch_flag,
                catch,
                limit_flag,
                limit,
            ] = tail
            else {
                return Err(Failure::Usage);
            };
            if expected_flag != "--expected-revision"
                || anchor_flag != "--anchor"
                || seconds_flag != "--interval-seconds"
                || catch_flag != "--catch-up"
                || limit_flag != "--item-limit"
            {
                return Err(Failure::Usage);
            }
            let expected = number::<u64>(expected)?;
            if expected >= i64::MAX as u64 {
                return Err(invalid());
            }
            let anchor = number::<i64>(anchor)?;
            let seconds = number::<NonZeroU32>(seconds)?;
            let limit = number::<NonZeroU32>(limit)?;
            let catch_up = match catch.to_str() {
                Some("all") => IntervalCatchUp::All,
                Some("latest") => IntervalCatchUp::Latest,
                _ => return Err(invalid()),
            };
            let policy =
                IntervalPolicy::new(anchor, seconds, catch_up, limit).map_err(|_| invalid())?;
            Operation::Revise { expected, policy }
        }
        Some("inspect-interval-schedule" | "plan-next-interval-cycle") => {
            let [schedule_flag, schedule, revision_flag, revision, rest @ ..] = tail else {
                return Err(Failure::Usage);
            };
            if schedule_flag != "--schedule" || revision_flag != "--revision" {
                return Err(Failure::Usage);
            }
            let reference = IntervalScheduleRef {
                schedule:
                    IntervalScheduleId::from_u64(number::<NonZeroI64>(schedule)?.get() as u64)
                        .map_err(|_| invalid())?,
                revision: NonZeroU64::new(number::<NonZeroI64>(revision)?.get() as u64)
                    .ok_or_else(invalid)?,
            };
            if command == "inspect-interval-schedule" {
                if !rest.is_empty() {
                    return Err(Failure::Usage);
                }
                Operation::Inspect(reference)
            } else {
                let [previous_flag, previous, time_flag, time] = rest else {
                    return Err(Failure::Usage);
                };
                if previous_flag != "--previous-tick" || time_flag != "--observed-at" {
                    return Err(Failure::Usage);
                }
                let previous = if previous == "none" {
                    None
                } else {
                    let tick = number::<u64>(previous)?;
                    if tick > i64::MAX as u64 {
                        return Err(invalid());
                    }
                    Some(IntervalSchedulePosition { reference, tick })
                };
                let cutoff = number::<i64>(time)?;
                Operation::Plan {
                    reference,
                    previous,
                    cutoff,
                }
            }
        }
        _ => return Err(Failure::Usage),
    };
    let name = if matches!(operation, Operation::Revise { .. }) {
        if input_terminal {
            return Err(Failure::Content(NativeContentError::InputTerminal));
        }
        Some(IntervalScheduleNameInput::from_reader(input).map_err(Failure::Content)?)
    } else {
        None
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match operation {
        Operation::Revise { expected, policy } => {
            let saved = native::revise_interval_schedule(
                &config,
                scope,
                name.as_ref().ok_or_else(invalid)?,
                expected,
                policy,
            )
            .map_err(Failure::Content)?;
            schedule_line(output, saved.schedule, Some(saved.replayed))
        }
        Operation::Inspect(reference) => {
            match native::inspect_interval_schedule(&config, scope, reference)
                .map_err(Failure::Content)?
            {
                Some(schedule) => schedule_line(output, schedule, None),
                None => writeln!(output, "interval schedule observed: found false")
                    .map_err(|_| Failure::Content(NativeContentError::Output)),
            }
        }
        Operation::Plan {
            reference,
            previous,
            cutoff,
        } => match native::plan_next_interval_cycle(&config, scope, reference, previous, cutoff)
            .map_err(Failure::Content)?
        {
            Some(receipt) => cycle_line(output, receipt),
            None => writeln!(output, "interval cycle observed: found false")
                .map_err(|_| Failure::Content(NativeContentError::Output)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};
    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("interval metadata and invalid grammar must not read stdin")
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
    const POLICY: [&str; 10] = [
        "--expected-revision",
        "0",
        "--anchor",
        "100",
        "--interval-seconds",
        "10",
        "--catch-up",
        "all",
        "--item-limit",
        "4",
    ];
    fn reference() -> IntervalScheduleRef {
        IntervalScheduleRef {
            schedule: IntervalScheduleId::from_u64(1).unwrap(),
            revision: NonZeroU64::MIN,
        }
    }
    #[test]
    fn interval_typed_scalars_terminal_and_strict_key_shape_precede_config_and_metadata_is_noread()
    {
        let path = std::path::Path::new("missing-interval-config");
        let revise = args("revise-interval-schedule", path, &POLICY);
        assert!(matches!(
            execute(&revise, &mut Vec::new(), NoRead, true),
            Err(Failure::Content(NativeContentError::InputTerminal))
        ));
        for (index, values) in [
            (4, &["0", "-1", "01", "9223372036854775808"][..]),
            (6, &["0", "-1", "01", "9223372036854775808"][..]),
            (8, &["-1", "01", "9223372036854775807"][..]),
            (10, &["-1", "01", "9223372036854775808"][..]),
            (12, &["0", "-1", "01", "4294967296"][..]),
            (14, &["All", "unknown", ""][..]),
            (16, &["0", "-1", "01", "4294967296"][..]),
        ] {
            for value in values {
                let mut invalid = revise.clone();
                invalid[index] = (*value).into();
                let mut output = Vec::new();
                let error = execute(&invalid, &mut output, NoRead, false).unwrap_err();
                assert!(!matches!(error, Failure::Configuration(_)));
                assert!(output.is_empty());
            }
        }
        assert!(matches!(
            execute(
                &revise,
                &mut Vec::new(),
                br#"{"key":"one","extra":0}"#.as_slice(),
                false
            ),
            Err(Failure::Content(NativeContentError::InvalidInput))
        ));
        assert!(matches!(
            execute(
                &revise,
                &mut Vec::new(),
                br#"{"key":"one"}"#.as_slice(),
                false
            ),
            Err(Failure::Configuration(_))
        ));
        for (command, tail) in [
            (
                "inspect-interval-schedule",
                vec!["--schedule", "1", "--revision", "1"],
            ),
            (
                "plan-next-interval-cycle",
                vec![
                    "--schedule",
                    "1",
                    "--revision",
                    "1",
                    "--previous-tick",
                    "none",
                    "--observed-at",
                    "135",
                ],
            ),
        ] {
            let valid = args(command, path, &tail);
            for terminal in [true, false] {
                assert!(matches!(
                    execute(&valid, &mut Vec::new(), NoRead, terminal),
                    Err(Failure::Configuration(_))
                ));
                for index in [4, 6, 8, 10] {
                    for value in ["0", "-1", "01", "9223372036854775808"] {
                        let mut invalid = valid.clone();
                        invalid[index] = value.into();
                        assert!(!matches!(
                            execute(&invalid, &mut Vec::new(), NoRead, terminal),
                            Err(Failure::Configuration(_))
                        ));
                    }
                }
            }
            let mut extra = valid;
            extra.push("extra".into());
            assert!(matches!(
                execute(&extra, &mut Vec::new(), NoRead, true),
                Err(Failure::Usage)
            ));
        }
        let plan = args(
            "plan-next-interval-cycle",
            path,
            &[
                "--schedule",
                "1",
                "--revision",
                "1",
                "--previous-tick",
                "none",
                "--observed-at",
                "135",
            ],
        );
        for value in ["None", "-1", "00", "9223372036854775808"] {
            let mut invalid = plan.clone();
            invalid[12] = value.into();
            assert!(!matches!(
                execute(&invalid, &mut Vec::new(), NoRead, false),
                Err(Failure::Configuration(_))
            ));
        }
        for value in ["none", "0", "9223372036854775807"] {
            let mut valid = plan.clone();
            valid[12] = value.into();
            assert!(matches!(
                execute(&valid, &mut Vec::new(), NoRead, true),
                Err(Failure::Configuration(_))
            ));
        }
        for value in ["-1", "01", "9223372036854775808"] {
            let mut invalid = plan.clone();
            invalid[14] = value.into();
            assert!(!matches!(
                execute(&invalid, &mut Vec::new(), NoRead, false),
                Err(Failure::Configuration(_))
            ));
        }
    }
    #[test]
    fn lost_interval_policy_and_plan_output_follow_closed_native_owner_and_recover_original_receipts()
     {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("interval-output").unwrap())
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
        struct PartialOutput<'a> {
            config: &'a BootstrapConfig,
            scope: ProvisionedScope,
            last: Option<u64>,
            prefix: Vec<u8>,
        }
        impl Write for PartialOutput<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let current =
                    native::inspect_interval_schedule(self.config, self.scope, reference())
                        .expect("native owner must close before output")
                        .unwrap();
                assert_eq!(current.last.map(|p| p.tick), self.last);
                if self.prefix.len() == 5 {
                    return Err(std::io::Error::other("owned output failure"));
                }
                let count = (5 - self.prefix.len()).min(bytes.len());
                self.prefix.extend_from_slice(&bytes[..count]);
                Ok(count)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let revise = args("revise-interval-schedule", &path, &POLICY);
        let body = br#"{"key":"private-schedule"}"#;
        let mut policy_output = PartialOutput {
            config: &config,
            scope,
            last: None,
            prefix: Vec::new(),
        };
        assert!(matches!(
            execute(&revise, &mut policy_output, body.as_slice(), false),
            Err(Failure::Content(NativeContentError::Output))
        ));
        assert_eq!(policy_output.prefix.len(), 5);
        let plan = args(
            "plan-next-interval-cycle",
            &path,
            &[
                "--schedule",
                "1",
                "--revision",
                "1",
                "--previous-tick",
                "none",
                "--observed-at",
                "135",
            ],
        );
        let mut plan_output = PartialOutput {
            config: &config,
            scope,
            last: Some(0),
            prefix: Vec::new(),
        };
        assert!(matches!(
            execute(&plan, &mut plan_output, NoRead, true),
            Err(Failure::Content(NativeContentError::Output))
        ));
        assert_eq!(plan_output.prefix.len(), 5);
        let previous = Some(IntervalSchedulePosition {
            reference: reference(),
            tick: 0,
        });
        native::plan_next_interval_cycle(&config, scope, reference(), previous, 135)
            .unwrap()
            .unwrap();
        native::close_discovery_cycle(
            &config,
            scope,
            taviolo_runtime::persistence::acquisitions::DiscoveryCycleId::from_u64(1).unwrap(),
        )
        .unwrap();
        let name = IntervalScheduleNameInput::from_reader(body.as_slice()).unwrap();
        native::revise_interval_schedule(
            &config,
            scope,
            &name,
            1,
            IntervalPolicy::new(
                200,
                NonZeroU32::new(20).unwrap(),
                IntervalCatchUp::Latest,
                NonZeroU32::new(2).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let mut output = Vec::new();
        assert!(execute(&revise, &mut output, body.as_slice(), false).is_ok());
        let policy = String::from_utf8(output).unwrap();
        assert!(policy.contains("revision 1, anchor 100, seconds 10, catch-up all, item-limit 4, last-tick 1, current false, replayed true\n"));
        assert!(!policy.contains("private-schedule"));
        let mut output = Vec::new();
        assert!(execute(&plan, &mut output, NoRead, true).is_ok());
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "interval cycle saved: schedule 1, revision 1, tick 0, scheduled-for 100, observed-at 135, previous-tick none, skipped-due 0, cycle 1, limit 4, admitted 0, closed true, replayed true\n"
        );
        assert!(!root.join("acquisition.key").exists());
    }
}
