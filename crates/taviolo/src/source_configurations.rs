use super::{Failure, LibraryId, PrincipalId, decimal};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    num::{NonZeroI64, NonZeroU64},
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{
        self, FeedSourceConfigurationDesiredInput, NativeContentError,
        Opds2SourceConfigurationDesiredInput, Opds12SourceConfigurationDesiredInput,
    },
    persistence::{
        acquisitions::{
            DiscoverySourceId, FeedSourceConfigurationRecord, FeedSourceConfigurationRef,
            Opds2SourceConfigurationRecord, Opds2SourceConfigurationRef,
            Opds12SourceConfigurationRecord, Opds12SourceConfigurationRef,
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
#[derive(Clone, Copy)]
enum Operation {
    Revise,
    Inspect,
    Head,
}
fn command(value: &OsStr) -> Option<(Family, Operation)> {
    Some(match value.to_str()? {
        "revise-feed-source-configuration" => (Family::Feed, Operation::Revise),
        "inspect-feed-source-configuration" => (Family::Feed, Operation::Inspect),
        "inspect-feed-source-configuration-head" => (Family::Feed, Operation::Head),
        "revise-opds2-source-configuration" => (Family::Opds2, Operation::Revise),
        "inspect-opds2-source-configuration" => (Family::Opds2, Operation::Inspect),
        "inspect-opds2-source-configuration-head" => (Family::Opds2, Operation::Head),
        "revise-opds12-source-configuration" => (Family::Opds12, Operation::Revise),
        "inspect-opds12-source-configuration" => (Family::Opds12, Operation::Inspect),
        "inspect-opds12-source-configuration-head" => (Family::Opds12, Operation::Head),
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
fn number(value: &OsStr) -> Result<NonZeroI64, Failure> {
    decimal::<String>(value)?.parse().map_err(|_| invalid())
}
struct Summary {
    source: u64,
    revision: u64,
    current: bool,
    recorded_at: i64,
    limits: String,
}
fn write_summary(
    output: &mut impl Write,
    family: &str,
    value: Option<Summary>,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    let Some(s) = value else {
        return writeln!(
            output,
            "{family} source configuration observed: found false"
        )
        .map_err(|_| failed_output());
    };
    let verb = if replayed.is_some() {
        "revised"
    } else {
        "observed"
    };
    write!(
        output,
        "{family} source configuration {verb}: source {}, revision {}, current {}, recorded-at {}",
        s.source, s.revision, s.current, s.recorded_at
    )
    .map_err(|_| failed_output())?;
    if let Some(replayed) = replayed {
        write!(output, ", replayed {replayed}").map_err(|_| failed_output())?;
    }
    writeln!(output, ", {}", s.limits).map_err(|_| failed_output())
}
fn feed_observed(
    output: &mut impl Write,
    value: Option<FeedSourceConfigurationRecord>,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    write_summary(
        output,
        "feed",
        value.map(|s| {
            let l = s.limits;
            Summary {
                source: s.reference.source.get(),
                revision: s.reference.revision.get(),
                current: s.current,
                recorded_at: s.recorded_at,
                limits: format!(
                    "bytes {}, entries {}, depth {}, text {}, representations {}",
                    l.max_bytes(),
                    l.max_entries(),
                    l.max_depth(),
                    l.max_text_bytes(),
                    l.max_representations()
                ),
            }
        }),
        replayed,
    )
}
fn opds2_observed(
    output: &mut impl Write,
    value: Option<Opds2SourceConfigurationRecord>,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    write_summary(
        output,
        "opds2",
        value.map(|s| {
            let l = s.limits;
            Summary {
                source: s.reference.source.get(),
                revision: s.reference.revision.get(),
                current: s.current,
                recorded_at: s.recorded_at,
                limits: format!(
                    "bytes {}, publications {}, depth {}, text {}, links {}, nodes {}",
                    l.max_bytes(),
                    l.max_publications(),
                    l.max_depth(),
                    l.max_text_bytes(),
                    l.max_links(),
                    l.max_nodes()
                ),
            }
        }),
        replayed,
    )
}
fn opds12_observed(
    output: &mut impl Write,
    value: Option<Opds12SourceConfigurationRecord>,
    replayed: Option<bool>,
) -> Result<(), Failure> {
    write_summary(output,"opds12",value.map(|s|{let l=s.limits.bounds();Summary{source:s.reference.source.get(),revision:s.reference.revision.get(),current:s.current,recorded_at:s.recorded_at,limits:format!("bytes {}, entries {}, depth {}, text {}, links {}, events {}, attributes {}, namespaces {}",l.bytes,l.entries,l.depth,l.text,l.links,l.events,l.attributes,l.namespaces)}}),replayed)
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
        source_flag,
        source,
        tail @ ..,
    ] = arguments
    else {
        return Err(Failure::Usage);
    };
    let (family, operation) = command(cmd).ok_or(Failure::Usage)?;
    if config_flag != "--config"
        || principal_flag != "--principal"
        || library_flag != "--library"
        || source_flag != "--source"
    {
        return Err(Failure::Usage);
    }
    let scope = ProvisionedScope {
        principal: PrincipalId(number(principal)?.get() as u128),
        library: LibraryId(number(library)?.get() as u128),
    };
    let source =
        DiscoverySourceId::from_u64(number(source)?.get() as u64).map_err(|_| invalid())?;
    let revision = match (operation, tail) {
        (Operation::Head, []) => 0,
        (Operation::Revise, [flag, value]) if flag == "--expected-revision" => {
            let n = decimal::<u64>(value)?;
            if n >= i64::MAX as u64 {
                return Err(invalid());
            }
            n
        }
        (Operation::Inspect, [flag, value]) if flag == "--revision" => {
            let n = decimal::<u64>(value)?;
            if n == 0 || n > i64::MAX as u64 {
                return Err(invalid());
            }
            n
        }
        _ => return Err(Failure::Usage),
    };
    enum Desired {
        Feed(FeedSourceConfigurationDesiredInput),
        Opds2(Opds2SourceConfigurationDesiredInput),
        Opds12(Opds12SourceConfigurationDesiredInput),
    }
    let desired = if matches!(operation, Operation::Revise) {
        if input_terminal {
            return Err(Failure::Content(NativeContentError::InputTerminal));
        }
        Some(match family {
            Family::Feed => Desired::Feed(
                FeedSourceConfigurationDesiredInput::from_reader(input)
                    .map_err(Failure::Content)?,
            ),
            Family::Opds2 => Desired::Opds2(
                Opds2SourceConfigurationDesiredInput::from_reader(input)
                    .map_err(Failure::Content)?,
            ),
            Family::Opds12 => Desired::Opds12(
                Opds12SourceConfigurationDesiredInput::from_reader(input)
                    .map_err(Failure::Content)?,
            ),
        })
    } else {
        None
    };
    let config =
        BootstrapConfig::from_file(std::path::Path::new(path)).map_err(Failure::Configuration)?;
    match (family, operation, desired) {
        (Family::Feed, Operation::Revise, Some(Desired::Feed(input))) => {
            let saved =
                native::revise_feed_source_configuration(&config, scope, source, revision, input)
                    .map_err(Failure::Content)?;
            feed_observed(output, Some(saved.configuration), Some(saved.replayed))
        }
        (Family::Feed, Operation::Inspect, None) => {
            let reference = FeedSourceConfigurationRef {
                source,
                revision: NonZeroU64::new(revision).ok_or_else(invalid)?,
            };
            let record = native::inspect_feed_source_configuration(&config, scope, reference)
                .map_err(Failure::Content)?
                .ok_or(Failure::Content(NativeContentError::NotFound))?;
            feed_observed(output, Some(record), None)
        }
        (Family::Feed, Operation::Head, None) => {
            let record = native::inspect_feed_source_configuration_head(&config, scope, source)
                .map_err(Failure::Content)?;
            feed_observed(output, record, None)
        }
        (Family::Opds2, Operation::Revise, Some(Desired::Opds2(input))) => {
            let saved =
                native::revise_opds2_source_configuration(&config, scope, source, revision, input)
                    .map_err(Failure::Content)?;
            opds2_observed(output, Some(saved.configuration), Some(saved.replayed))
        }
        (Family::Opds2, Operation::Inspect, None) => {
            let reference = Opds2SourceConfigurationRef {
                source,
                revision: NonZeroU64::new(revision).ok_or_else(invalid)?,
            };
            let record = native::inspect_opds2_source_configuration(&config, scope, reference)
                .map_err(Failure::Content)?
                .ok_or(Failure::Content(NativeContentError::NotFound))?;
            opds2_observed(output, Some(record), None)
        }
        (Family::Opds2, Operation::Head, None) => {
            let record = native::inspect_opds2_source_configuration_head(&config, scope, source)
                .map_err(Failure::Content)?;
            opds2_observed(output, record, None)
        }
        (Family::Opds12, Operation::Revise, Some(Desired::Opds12(input))) => {
            let saved =
                native::revise_opds12_source_configuration(&config, scope, source, revision, input)
                    .map_err(Failure::Content)?;
            opds12_observed(output, Some(saved.configuration), Some(saved.replayed))
        }
        (Family::Opds12, Operation::Inspect, None) => {
            let reference = Opds12SourceConfigurationRef {
                source,
                revision: NonZeroU64::new(revision).ok_or_else(invalid)?,
            };
            let record = native::inspect_opds12_source_configuration(&config, scope, reference)
                .map_err(Failure::Content)?
                .ok_or(Failure::Content(NativeContentError::NotFound))?;
            opds12_observed(output, Some(record), None)
        }
        (Family::Opds12, Operation::Head, None) => {
            let record = native::inspect_opds12_source_configuration_head(&config, scope, source)
                .map_err(Failure::Content)?;
            opds12_observed(output, record, None)
        }
        _ => Err(invalid()),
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
            panic!("metadata and invalid syntax must not read input")
        }
    }
    fn args(
        command: &str,
        config: &Path,
        scope: ProvisionedScope,
        source: u64,
        revision: Option<&str>,
    ) -> Vec<OsString> {
        let mut a = vec![
            command.into(),
            "--config".into(),
            config.into(),
            "--principal".into(),
            scope.principal.0.to_string().into(),
            "--library".into(),
            scope.library.0.to_string().into(),
            "--source".into(),
            source.to_string().into(),
        ];
        if let Some(v) = revision {
            a.push(
                if command.starts_with("revise-") {
                    "--expected-revision"
                } else {
                    "--revision"
                }
                .into(),
            );
            a.push(v.into())
        }
        a
    }
    #[test]
    fn all_family_command_grammar_and_terminal_refusal_precede_configuration_and_input() {
        let scope = ProvisionedScope {
            principal: PrincipalId(1),
            library: LibraryId(1),
        };
        let missing = Path::new("owned-missing-source-configuration.json");
        for family in ["feed", "opds2", "opds12"] {
            for (verb, suffix, revision) in [
                ("revise", "", Some("0")),
                ("inspect", "", Some("1")),
                ("inspect", "-head", None),
            ] {
                let cmd = format!("{verb}-{family}-source-configuration{suffix}");
                let valid = args(&cmd, missing, scope, 1, revision);
                assert!(recognizes(OsStr::new(&cmd)));
                let result = execute(&valid, &mut Vec::new(), NoRead, true);
                if verb == "revise" {
                    assert!(matches!(
                        result,
                        Err(Failure::Content(NativeContentError::InputTerminal))
                    ))
                } else {
                    assert!(matches!(result, Err(Failure::Configuration(_))))
                }
                for index in [4, 6, 8] {
                    for invalid in ["0", "01", "-1", "9223372036854775808"] {
                        let mut a = valid.clone();
                        a[index] = invalid.into();
                        assert!(!matches!(
                            execute(&a, &mut Vec::new(), NoRead, false),
                            Err(Failure::Configuration(_))
                        ))
                    }
                }
                if revision.is_some() {
                    for invalid in if verb == "revise" {
                        vec!["01", "-1", "9223372036854775807"]
                    } else {
                        vec!["0", "01", "9223372036854775808"]
                    } {
                        let mut a = valid.clone();
                        a[10] = invalid.into();
                        assert!(!matches!(
                            execute(&a, &mut Vec::new(), NoRead, false),
                            Err(Failure::Configuration(_))
                        ))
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
    fn rejected_configuration_output_observes_acknowledged_close_and_original_retry_after_later_edit()
     {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("source-config-cli-output").unwrap(),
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
        let cfg = BootstrapConfig::from_file(&config).unwrap();
        native::set_download_grant(&cfg, scope, true).unwrap();
        let identity = native::DiscoverySourceIdentityInput::from_reader(
            br#"{"namespace":"configuration-output","identifier":"owned-source"}"#.as_slice(),
        )
        .unwrap();
        let source = native::register_discovery_source(&cfg, scope, &identity)
            .unwrap()
            .source
            .id
            .get();
        struct Reject<'a>(&'a Path);
        impl Write for Reject<'_> {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                let _closed = StateAuthority::try_acquire(self.0)
                    .expect("configuration owner must close before output");
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for (family, limits) in [
            (
                "feed",
                serde_json::json!({"bytes":65536,"entries":64,"depth":16,"text":4096,"representations":4}),
            ),
            (
                "opds2",
                serde_json::json!({"bytes":65536,"publications":64,"depth":16,"text":4096,"links":32,"nodes":8192}),
            ),
            (
                "opds12",
                serde_json::json!({"bytes":65536,"entries":64,"depth":16,"text":4096,"links":32,"events":8192,"attributes":32,"namespaces":256}),
            ),
        ] {
            let body = serde_json::json!({"document":"https://source.example.test/private-original","limits":limits});
            let command = format!("revise-{family}-source-configuration");
            let first = args(&command, &config, scope, source, Some("0"));
            assert!(matches!(
                execute(
                    &first,
                    &mut Reject(&root),
                    body.to_string().as_bytes(),
                    false
                ),
                Err(Failure::Content(NativeContentError::Output))
            ));
            let mut later = body.clone();
            later["limits"]["bytes"] = 131072.into();
            execute(
                &args(&command, &config, scope, source, Some("1")),
                &mut Vec::new(),
                later.to_string().as_bytes(),
                false,
            )
            .unwrap_or_else(|_| panic!("later configuration must succeed"));
            let mut out = Vec::new();
            execute(&first, &mut out, body.to_string().as_bytes(), false)
                .unwrap_or_else(|_| panic!("same original request must recover revision one"));
            let text = String::from_utf8(out).unwrap();
            assert!(
                text.contains("revision 1, current false")
                    && text.contains("replayed true")
                    && text.contains("bytes 65536")
            );
            assert!(!text.contains("private-original"));
        }
    }
}
