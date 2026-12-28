use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::{NonZeroI64, NonZeroU64},
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, DiscoveryPageObservationInput, NativeContentError},
    persistence::{
        acquisitions::{
            DiscoveryCycleId, DiscoveryEligibility, DiscoveryPageEnd, DiscoveryPageRecord,
            DiscoveryPageRef,
        },
        local_authority::ProvisionedScope,
    },
};

pub(super) fn recognizes(command: &OsStr) -> bool {
    matches!(
        command.to_str(),
        Some("record-discovery-page" | "inspect-discovery-page" | "inspect-discovery-page-head")
    )
}
fn invalid() -> Failure {
    Failure::Content(NativeContentError::InvalidInput)
}
fn number<T: std::str::FromStr>(value: &OsStr) -> Result<T, Failure> {
    decimal::<String>(value)?.parse().map_err(|_| invalid())
}
enum Operation {
    Record {
        previous: u64,
        time: i64,
        end: DiscoveryPageEnd,
    },
    Inspect(DiscoveryPageRef),
    Head(DiscoveryCycleId),
}
fn eligibility(value: DiscoveryEligibility) -> &'static str {
    match value {
        DiscoveryEligibility::Eligible => "eligible",
        DiscoveryEligibility::Ineligible => "ineligible",
        DiscoveryEligibility::Undetermined => "undetermined",
    }
}
fn line(
    output: &mut impl Write,
    page: DiscoveryPageRecord,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    let verb = if replayed.is_some() {
        "saved"
    } else {
        "observed"
    };
    let suffix = replayed.map_or_else(String::new, |v| format!(", replayed {v}"));
    let end = match page.end {
        DiscoveryPageEnd::More => "more",
        DiscoveryPageEnd::Exhausted => "exhausted",
    };
    let eligible = page
        .items
        .iter()
        .filter(|v| v.eligibility == DiscoveryEligibility::Eligible)
        .count();
    let ineligible = page
        .items
        .iter()
        .filter(|v| v.eligibility == DiscoveryEligibility::Ineligible)
        .count();
    let undetermined = page
        .items
        .iter()
        .filter(|v| v.eligibility == DiscoveryEligibility::Undetermined)
        .count();
    let admitted = page.items.iter().filter(|v| v.admission.is_some()).count();
    writeln!(output,"discovery page {verb}: cycle {}, sequence {}, source {}, observed-at {}, end {end}, seen {}, eligible {eligible}, ineligible {ineligible}, undetermined {undetermined}, admitted {admitted}, cycle-admitted {}, cycle-limit {}, cycle-closed {}, current {}{suffix}",page.reference.cycle.get(),page.reference.sequence,page.binding.source.get(),page.observed_at,page.items.len(),page.cycle.admitted,page.cycle.item_limit,page.cycle.closed,page.current).map_err(|_|Failure::Content(NativeContentError::Output))?;
    for item in page.items {
        let (job, ordinal) = item.admission.map_or_else(
            || ("none".to_owned(), "none".to_owned()),
            |a| (a.job.get().to_string(), a.ordinal.get().to_string()),
        );
        writeln!(
            output,
            "page item: ordinal {}, eligibility {}, job {job}, admission-ordinal {ordinal}",
            item.ordinal,
            eligibility(item.eligibility)
        )
        .map_err(|_| Failure::Content(NativeContentError::Output))?;
    }
    Ok(())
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
        principal: PrincipalId(number::<NonZeroI64>(principal)?.get() as u128),
        library: LibraryId(number::<NonZeroI64>(library)?.get() as u128),
    };
    let cycle = DiscoveryCycleId::from_u64(number::<NonZeroI64>(cycle)?.get() as u64)
        .map_err(|_| invalid())?;
    let operation = match command.to_str() {
        Some("record-discovery-page") => {
            let [previous_flag, previous, time_flag, time, end_flag, end] = tail else {
                return Err(Failure::Usage);
            };
            if previous_flag != "--expected-previous"
                || time_flag != "--observed-at"
                || end_flag != "--end"
            {
                return Err(Failure::Usage);
            }
            let previous = number::<u64>(previous)?;
            if previous >= i64::MAX as u64 {
                return Err(invalid());
            }
            let time = number::<i64>(time)?;
            let end = match end.to_str() {
                Some("more") => DiscoveryPageEnd::More,
                Some("exhausted") => DiscoveryPageEnd::Exhausted,
                _ => return Err(invalid()),
            };
            Operation::Record {
                previous,
                time,
                end,
            }
        }
        Some("inspect-discovery-page") => {
            let [flag, sequence] = tail else {
                return Err(Failure::Usage);
            };
            if flag != "--sequence" {
                return Err(Failure::Usage);
            }
            Operation::Inspect(DiscoveryPageRef {
                cycle,
                sequence: NonZeroU64::new(number::<NonZeroI64>(sequence)?.get() as u64)
                    .ok_or_else(invalid)?,
            })
        }
        Some("inspect-discovery-page-head") if tail.is_empty() => Operation::Head(cycle),
        _ => return Err(Failure::Usage),
    };
    let observations = if matches!(operation, Operation::Record { .. }) {
        if input_terminal {
            return Err(Failure::Content(NativeContentError::InputTerminal));
        }
        Some(DiscoveryPageObservationInput::from_reader(input).map_err(Failure::Content)?)
    } else {
        None
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    let page = match operation {
        Operation::Record {
            previous,
            time,
            end,
        } => {
            let input = observations
                .ok_or_else(invalid)?
                .into_request(cycle, previous, time, end);
            let saved =
                native::record_discovery_page(&config, scope, input).map_err(Failure::Content)?;
            return line(output, saved.page, Some(saved.replayed));
        }
        Operation::Inspect(reference) => {
            native::inspect_discovery_page(&config, scope, reference).map_err(Failure::Content)?
        }
        Operation::Head(cycle) => {
            native::inspect_discovery_page_head(&config, scope, cycle).map_err(Failure::Content)?
        }
    };
    match page {
        Some(page) => line(output, page, None),
        None => writeln!(output, "discovery page observed: found false")
            .map_err(|_| Failure::Content(NativeContentError::Output)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU32;
    use taviolo_runtime::{
        execution::native::DiscoverySourceIdentityInput,
        persistence::{
            acquisitions::{DiscoveryCycleKey, DiscoveryCycleSourceInput, DiscoverySourceId},
            local_authority::{ProvisioningKey, provision_local_scope},
        },
    };
    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("page metadata and invalid syntax must not read input")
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
    fn page_scalar_terminal_and_document_checks_precede_config_and_metadata_never_reads() {
        let path = std::path::Path::new("missing-page-config");
        let tail = [
            "--expected-previous",
            "0",
            "--observed-at",
            "100",
            "--end",
            "more",
        ];
        let record = args("record-discovery-page", path, &tail);
        assert!(matches!(
            execute(&record, &mut Vec::new(), NoRead, true),
            Err(Failure::Content(NativeContentError::InputTerminal))
        ));
        for (index, values) in [
            (4, &["0", "01", "-1", "9223372036854775808"][..]),
            (6, &["0", "01", "-1", "9223372036854775808"][..]),
            (8, &["0", "01", "-1", "9223372036854775808"][..]),
            (10, &["-1", "01", "9223372036854775807"][..]),
            (12, &["-1", "01", "9223372036854775808"][..]),
            (14, &["More", "unknown", ""][..]),
        ] {
            for value in values {
                let mut invalid = record.clone();
                invalid[index] = (*value).into();
                let mut output = Vec::new();
                let error = execute(&invalid, &mut output, NoRead, false).unwrap_err();
                assert!(!matches!(error, Failure::Configuration(_)));
                assert!(output.is_empty());
            }
        }
        let bad=br#"{"key":"page","items":[{"item":"one","eligibility":"eligible"},{"item":"one","eligibility":"ineligible"}]}"#;
        assert!(matches!(
            execute(&record, &mut Vec::new(), bad.as_slice(), false),
            Err(Failure::Content(NativeContentError::InvalidInput))
        ));
        assert!(matches!(
            execute(
                &record,
                &mut Vec::new(),
                br#"{"key":"page","items":[]}"#.as_slice(),
                false
            ),
            Err(Failure::Configuration(_))
        ));
        for (command, tail) in [
            ("inspect-discovery-page", &["--sequence", "1"][..]),
            ("inspect-discovery-page-head", &[][..]),
        ] {
            for terminal in [true, false] {
                let valid = args(command, path, tail);
                assert!(matches!(
                    execute(&valid, &mut Vec::new(), NoRead, terminal),
                    Err(Failure::Configuration(_))
                ));
                for index in [4, 6, 8] {
                    let mut invalid = valid.clone();
                    invalid[index] = "0".into();
                    assert!(!matches!(
                        execute(&invalid, &mut Vec::new(), NoRead, terminal),
                        Err(Failure::Configuration(_))
                    ));
                }
            }
        }
        for value in ["0", "01", "-1", "9223372036854775808"] {
            assert!(!matches!(
                execute(
                    &args("inspect-discovery-page", path, &["--sequence", value]),
                    &mut Vec::new(),
                    NoRead,
                    false
                ),
                Err(Failure::Configuration(_))
            ));
        }
        for (command, tail) in [
            ("inspect-discovery-page-head", vec!["--sequence", "1"]),
            ("inspect-discovery-page", vec!["--sequence", "1", "extra"]),
            (
                "record-discovery-page",
                vec![
                    "--expected-previous",
                    "0",
                    "--end",
                    "more",
                    "--observed-at",
                    "100",
                ],
            ),
        ] {
            assert!(matches!(
                execute(&args(command, path, &tail), &mut Vec::new(), NoRead, false),
                Err(Failure::Usage)
            ));
        }
    }
    #[test]
    fn lost_page_output_recovers_exact_old_observations_after_new_head_and_native_close() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("page-output").unwrap()).unwrap();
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
        native::bind_discovery_cycle_source(
            &config,
            scope,
            DiscoveryCycleSourceInput {
                cycle,
                source: DiscoverySourceId::from_u64(1).unwrap(),
                alias: None,
            },
        )
        .unwrap();
        let record = args(
            "record-discovery-page",
            &path,
            &[
                "--expected-previous",
                "0",
                "--observed-at",
                "100",
                "--end",
                "more",
            ],
        );
        let body =
            br#"{"key":"private-page","items":[{"item":"private-item","eligibility":"eligible"}]}"#;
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
            execute(&record, &mut output, body.as_slice(), false),
            Err(Failure::Content(NativeContentError::Output))
        ));
        assert_eq!(output.0.len(), 5);
        let original = native::inspect_discovery_page_head(&config, scope, cycle)
            .unwrap()
            .unwrap();
        assert_eq!(original.reference.sequence.get(), 1);
        let next = DiscoveryPageObservationInput::from_reader(
            br#"{"key":"second","items":[]}"#.as_slice(),
        )
        .unwrap()
        .into_request(cycle, 1, 200, DiscoveryPageEnd::Exhausted);
        native::record_discovery_page(&config, scope, next).unwrap();
        native::close_discovery_cycle(&config, scope, cycle).unwrap();
        let mut retry = Vec::new();
        assert!(execute(&record, &mut retry, body.as_slice(), false).is_ok());
        let retry = String::from_utf8(retry).unwrap();
        assert!(
            retry.contains("sequence 1, source 1, observed-at 100, end more, seen 1, eligible 1")
        );
        assert!(retry.contains("cycle-closed true, current false, replayed true\n"));
        assert!(retry.ends_with(
            "page item: ordinal 1, eligibility eligible, job none, admission-ordinal none\n"
        ));
        assert!(!retry.contains("private-page") && !retry.contains("private-item"));
        for (command, tail, sequence) in [
            (
                "inspect-discovery-page",
                vec!["--sequence", "1"],
                "sequence 1, source 1",
            ),
            (
                "inspect-discovery-page-head",
                vec![],
                "sequence 2, source 1",
            ),
        ] {
            let mut output = Vec::new();
            assert!(execute(&args(command, &path, &tail), &mut output, NoRead, true).is_ok());
            assert!(String::from_utf8(output).unwrap().contains(sequence));
        }
        assert!(!root.join("acquisition.key").exists());
    }
}
