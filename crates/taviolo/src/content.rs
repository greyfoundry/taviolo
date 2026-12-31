use super::{Failure, decimal};
use std::{
    ffi::OsString,
    io::{Read, Write},
    path::Path,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    content::{RetiredStageId, StoredAsset, StoredAssetId},
    credentials::PrincipalId,
    execution::native::{self, HttpFetchSettings, NativeContentError},
    persistence::{
        acquisitions::{
            AcquisitionId, AcquisitionKey, AcquisitionQueueEntry, SourceCooldownId, SourceUri,
        },
        local_authority::ProvisionedScope,
        local_profiles::LibraryId,
    },
};

pub(super) fn recognizes(command: &std::ffi::OsStr) -> bool {
    matches!(
        command.to_str(),
        Some(
            "grant-local-download"
                | "revoke-local-download"
                | "fetch-http"
                | "inspect-http"
                | "cancel-http"
                | "list-http"
                | "list-http-json-v1"
                | "verify-asset"
                | "read-asset"
                | "recover-http-partials"
                | "retry-http-partials"
                | "recover-prepared-assets"
                | "list-retained-partials"
                | "cleanup-retained-partial"
                | "list-source-cooldowns"
                | "clear-source-cooldown"
        )
    )
}
fn number<T: std::str::FromStr>(value: &std::ffi::OsStr) -> Result<T, Failure> {
    decimal(value).map_err(|_| Failure::Content(NativeContentError::InvalidInput))
}
fn asset_line(output: &mut impl Write, asset: StoredAsset, verb: &str) -> Result<(), Failure> {
    let digest = asset
        .sha256
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    writeln!(
        output,
        "asset {verb}: asset {}, bytes {}, sha256 {digest}",
        asset.id.get(),
        asset.byte_length
    )
    .map_err(|_| Failure::Content(NativeContentError::Output))
}

pub(super) fn execute(
    arguments: &[OsString],
    output: &mut impl Write,
    input: impl Read,
    input_terminal: bool,
    output_terminal: bool,
) -> Result<(), Failure> {
    if arguments
        .first()
        .is_some_and(|v| v == "list-source-cooldowns")
    {
        let [_, flag, path, after_flag, after, limit_flag, limit] = arguments else {
            return Err(Failure::Usage);
        };
        if flag != "--config" || after_flag != "--after-cooldown" || limit_flag != "--limit" {
            return Err(Failure::Usage);
        }
        let after = if after == "0" {
            None
        } else {
            Some(
                SourceCooldownId::parse(
                    after
                        .to_str()
                        .ok_or(Failure::Content(NativeContentError::InvalidInput))?,
                )
                .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?,
            )
        };
        let limit = std::num::NonZeroU8::new(number(limit)?)
            .ok_or(Failure::Content(NativeContentError::InvalidInput))?;
        let config = BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
        let batch =
            native::list_source_cooldowns(&config, after, limit).map_err(Failure::Content)?;
        writeln!(
            output,
            "source cooldown history: entries {}, after-cooldown {}",
            batch.entries.len(),
            batch
                .last_examined
                .map_or_else(|| "0".to_owned(), |id| id.to_string())
        )
        .map_err(|_| Failure::Content(NativeContentError::Output))?;
        for entry in batch.entries {
            writeln!(output,"source cooldown: {}, scope {:?}, revision {}, principal {}, library {}, job {}, generation {}, status {}, observed {}, not-before {}",entry.id,entry.scope,entry.revision,entry.principal.0,entry.library.0,entry.last_job.get(),entry.last_generation,entry.last_status,entry.observed_at,entry.not_before.map_or_else(||"manual-pause".to_owned(),|t|t.to_string())).map_err(|_|Failure::Content(NativeContentError::Output))?;
        }
        return Ok(());
    }
    if arguments
        .first()
        .is_some_and(|v| v == "clear-source-cooldown")
    {
        let [_, flag, path, id_flag, id, revision_flag, revision] = arguments else {
            return Err(Failure::Usage);
        };
        if flag != "--config" || id_flag != "--cooldown" || revision_flag != "--expected-revision" {
            return Err(Failure::Usage);
        }
        let id = SourceCooldownId::parse(
            id.to_str()
                .ok_or(Failure::Content(NativeContentError::InvalidInput))?,
        )
        .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?;
        let revision: u64 = number(revision)?;
        if revision == 0 || revision >= i64::MAX as u64 {
            return Err(Failure::Content(NativeContentError::InvalidInput));
        }
        let config = BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
        let cleared =
            native::clear_source_cooldown(&config, id, revision).map_err(Failure::Content)?;
        writeln!(output,"source cooldown cleared: {}, revision {}; jobs and retained bytes unchanged; inspect before repeating after lost output",cleared.id,cleared.revision).map_err(|_|Failure::Content(NativeContentError::SourcePolicyOutput))?;
        return Ok(());
    }
    if arguments
        .first()
        .is_some_and(|v| v == "list-retained-partials")
    {
        let [_, flag, path, after_flag, after, limit_flag, limit] = arguments else {
            return Err(Failure::Usage);
        };
        if flag != "--config" || after_flag != "--after-stage" || limit_flag != "--limit" {
            return Err(Failure::Usage);
        }
        let after = if after == "0" {
            None
        } else {
            Some(
                RetiredStageId::parse(
                    after
                        .to_str()
                        .ok_or(Failure::Content(NativeContentError::InvalidInput))?,
                )
                .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?,
            )
        };
        let limit = std::num::NonZeroU8::new(number(limit)?)
            .ok_or(Failure::Content(NativeContentError::InvalidInput))?;
        let config = BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
        let batch =
            native::list_retained_partials(&config, after, limit).map_err(Failure::Content)?;
        writeln!(
            output,
            "retired partial history: entries {}, after-stage {}",
            batch.entries.len(),
            batch
                .last_examined
                .map_or_else(|| "0".to_owned(), |id| id.to_string())
        )
        .map_err(|_| Failure::Content(NativeContentError::Output))?;
        for entry in batch.entries {
            writeln!(output,"retired stage: {}, job {}, generation {}, reservation {}, retained {}, cleanup {:?}",entry.id,entry.job.get(),entry.generation.get(),entry.reservation_bytes,entry.retained_reservation_bytes,entry.cleanup).map_err(|_|Failure::Content(NativeContentError::Output))?;
        }
        return Ok(());
    }
    if arguments
        .first()
        .is_some_and(|v| v == "cleanup-retained-partial")
    {
        let [_, flag, path, id_flag, id] = arguments else {
            return Err(Failure::Usage);
        };
        if flag != "--config" || id_flag != "--stage" {
            return Err(Failure::Usage);
        }
        let id = RetiredStageId::parse(
            id.to_str()
                .ok_or(Failure::Content(NativeContentError::InvalidInput))?,
        )
        .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?;
        let config = BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
        let result = native::cleanup_retained_partial(&config, id).map_err(Failure::Content)?;
        writeln!(output,"namespace cleanup confirmed: stage {}, job {}, generation {}, historical reservation {}; measure physical space separately",id,result.lease.attempt().job.get(),result.lease.attempt().generation.get(),result.released_reservation_bytes).map_err(|_|Failure::Content(NativeContentError::Output))?;
        return Ok(());
    }
    if arguments.first().is_some_and(|value| {
        matches!(
            value.to_str(),
            Some("recover-http-partials" | "retry-http-partials" | "recover-prepared-assets")
        )
    }) {
        let [
            command,
            flag,
            path,
            after_flag,
            after,
            limit_flag,
            limit,
            tail @ ..,
        ] = arguments
        else {
            return Err(Failure::Usage);
        };
        if flag != "--config" || after_flag != "--after-job" || limit_flag != "--limit" {
            return Err(Failure::Usage);
        }
        let retry_at = match (command.to_str(), tail) {
            (Some("recover-http-partials" | "recover-prepared-assets"), []) => None,
            (Some("retry-http-partials"), [flag, time]) if flag == "--not-before" => {
                let time: i64 = number(time)?;
                if time < 0 {
                    return Err(Failure::Content(NativeContentError::InvalidInput));
                }
                Some(time)
            }
            _ => return Err(Failure::Usage),
        };
        let after: u64 = number(after)?;
        let after = if after == 0 {
            None
        } else {
            Some(
                AcquisitionId::from_u64(after)
                    .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?,
            )
        };
        let limit = std::num::NonZeroU8::new(number(limit)?)
            .ok_or(Failure::Content(NativeContentError::InvalidInput))?;
        let config = BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
        if command == "recover-prepared-assets" {
            let batch =
                native::recover_prepared_assets(&config, after, limit).map_err(Failure::Content)?;
            writeln!(
                output,
                "prepared content recovery: completed {}, blocked {}, after-job {}",
                batch.completed.len(),
                batch.blocked.len(),
                batch.last_examined.map_or(0, AcquisitionId::get)
            )
            .map_err(|_| Failure::Content(NativeContentError::Output))?;
            for asset in batch.completed {
                asset_line(output, asset, "recovered")?;
            }
            for blocked in batch.blocked {
                writeln!(
                    output,
                    "prepared recovery blocked: job {}, {}",
                    blocked.job.get(),
                    blocked.error
                )
                .map_err(|_| Failure::Content(NativeContentError::Output))?;
            }
            return Ok(());
        }
        let batch = match retry_at {
            Some(time) => native::retry_http_partials(&config, after, limit, time),
            None => native::recover_http_partials(&config, after, limit),
        }
        .map_err(Failure::Content)?;
        let action = if retry_at.is_some() {
            "retry policy"
        } else {
            "recovery"
        };
        writeln!(
            output,
            "HTTP partial {action}: retired {}, blocked {}, after-job {}; bytes preserved",
            batch.reconciled.len(),
            batch.blocked.len(),
            batch.last_examined.map_or(0, AcquisitionId::get)
        )
        .map_err(|_| Failure::Content(NativeContentError::Output))?;
        if retry_at.is_some() {
            for retired in &batch.reconciled {
                writeln!(
                    output,
                    "HTTP stopped outcome: job {}, state {:?}, retained bytes {}",
                    retired.record.id.get(),
                    retired.record.snapshot.state,
                    retired.retained_reservation_bytes
                )
                .map_err(|_| Failure::Content(NativeContentError::Output))?;
            }
        }
        for blocked in batch.blocked {
            writeln!(
                output,
                "HTTP recovery blocked: job {}, {}",
                blocked.job.get(),
                blocked.error
            )
            .map_err(|_| Failure::Content(NativeContentError::Output))?;
        }
        return Ok(());
    }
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
    let principal: u128 = number(principal)?;
    let library: u128 = number(library)?;
    if principal == 0 || library == 0 || principal > i64::MAX as u128 || library > i64::MAX as u128
    {
        return Err(Failure::Content(NativeContentError::InvalidInput));
    }
    let scope = ProvisionedScope {
        principal: PrincipalId(principal),
        library: LibraryId(library),
    };
    match (command.to_str(), tail) {
        (Some("list-http" | "list-http-json-v1"), [after_flag, after, limit_flag, limit])
            if after_flag == "--after-job" && limit_flag == "--limit" =>
        {
            let after: u64 = number(after)?;
            let after = if after == 0 {
                None
            } else {
                Some(
                    AcquisitionId::from_u64(after)
                        .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?,
                )
            };
            let limit = std::num::NonZeroU8::new(number(limit)?)
                .ok_or(Failure::Content(NativeContentError::InvalidInput))?;
            let config =
                BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
            if command == "list-http-json-v1" {
                let json = native::list_http_jobs_json_v1(&config, scope, after, limit)
                    .map_err(Failure::Content)?;
                return writeln!(output, "{json}")
                    .map_err(|_| Failure::Content(NativeContentError::Output));
            }
            let page =
                native::list_http_jobs(&config, scope, after, limit).map_err(Failure::Content)?;
            writeln!(
                output,
                "HTTP queue: entries {}, next-after-job {}",
                page.entries.len(),
                page.next_after.map_or(0, AcquisitionId::get)
            )
            .map_err(|_| Failure::Content(NativeContentError::Output))?;
            for entry in page.entries {
                match entry {
                    AcquisitionQueueEntry::Record(record) => writeln!(
                        output,
                        "HTTP job: {}, state {:?}, attempts {}, max-bytes {}",
                        record.id.get(),
                        record.snapshot.state,
                        record.snapshot.attempts,
                        record.max_bytes
                    ),
                    AcquisitionQueueEntry::Blocked(id) => writeln!(
                        output,
                        "HTTP job blocked: {}, acquisition state is incompatible or damaged",
                        id.get()
                    ),
                }
                .map_err(|_| Failure::Content(NativeContentError::Output))?;
            }
            Ok(())
        }
        (Some("grant-local-download" | "revoke-local-download"), []) => {
            let enabled = command == "grant-local-download";
            let config =
                BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
            let changed =
                native::set_download_grant(&config, scope, enabled).map_err(Failure::Content)?;
            writeln!(
                output,
                "local download permission: enabled {enabled}, changed {changed}"
            )
            .map_err(|_| Failure::Content(NativeContentError::Output))
        }
        (Some("fetch-http"), [key_flag, key, bytes_flag, bytes, temp_flag, temp, pin @ ..])
            if key_flag == "--request-key"
                && bytes_flag == "--max-bytes"
                && temp_flag == "--max-temp-bytes" =>
        {
            let key = AcquisitionKey::parse(
                key.to_str()
                    .ok_or(Failure::Content(NativeContentError::InvalidInput))?,
            )
            .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?;
            let pin = match pin {
                [] => None,
                [origin_flag, origin, address_flag, address]
                    if origin_flag == "--pin-origin" && address_flag == "--pin-address" =>
                {
                    Some((
                        origin
                            .to_str()
                            .ok_or(Failure::Content(NativeContentError::InvalidInput))?,
                        address
                            .to_str()
                            .ok_or(Failure::Content(NativeContentError::InvalidInput))?
                            .parse()
                            .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?,
                    ))
                }
                _ => return Err(Failure::Usage),
            };
            let settings = HttpFetchSettings::new(number(bytes)?, number(temp)?, pin)
                .map_err(Failure::Content)?;
            if input_terminal {
                return Err(Failure::Content(NativeContentError::InputTerminal));
            }
            let source = SourceUri::from_reader(input)
                .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?;
            let config =
                BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
            let asset = native::fetch_http(&config, scope, &key, source, settings, output)
                .map_err(Failure::Content)?;
            asset_line(output, asset, "available")
        }
        (Some("inspect-http" | "cancel-http"), [flag, id]) if flag == "--job" => {
            let id = AcquisitionId::from_u64(number(id)?)
                .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?;
            let config =
                BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
            let record = if command == "cancel-http" {
                native::cancel_http(&config, scope, id)
            } else {
                native::inspect_http(&config, scope, id)
            }
            .map_err(Failure::Content)?
            .ok_or(Failure::Content(NativeContentError::NotFound))?;
            if command == "cancel-http" {
                return writeln!(
                    output,
                    "HTTP cancellation: job {}, state {:?}, attempts {}; physical stop not confirmed",
                    record.id.get(), record.snapshot.state, record.snapshot.attempts
                )
                .map_err(|_| Failure::Content(NativeContentError::Output));
            }
            writeln!(
                output,
                "HTTP job: {}, state {:?}, attempts {}",
                record.id.get(),
                record.snapshot.state,
                record.snapshot.attempts
            )
            .map_err(|_| Failure::Content(NativeContentError::Output))
        }
        (Some("verify-asset" | "read-asset"), [flag, id]) if flag == "--asset" => {
            let id = StoredAssetId::from_u64(number(id)?)
                .map_err(|_| Failure::Content(NativeContentError::InvalidInput))?;
            if command == "read-asset" && output_terminal {
                return Err(Failure::Content(NativeContentError::OutputTerminal));
            }
            let config =
                BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
            if command == "read-asset" {
                native::read_asset(&config, scope, id, output).map_err(Failure::Content)
            } else {
                asset_line(
                    output,
                    native::verify_asset(&config, scope, id).map_err(Failure::Content)?,
                    "verified",
                )
            }
        }
        _ => Err(Failure::Usage),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct NeverRead;
    impl Read for NeverRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("invalid/terminal command must not read input")
        }
    }
    #[test]
    fn queue_cursor_and_page_bounds_are_checked_before_config_or_stdin() {
        for command in ["list-http", "list-http-json-v1"] {
            for (after, limit) in [
                ("0", "0"),
                ("0", "256"),
                ("-1", "1"),
                ("01", "1"),
                ("9223372036854775808", "1"),
                ("0", "01"),
            ] {
                let args: Vec<OsString> = [
                    command,
                    "--config",
                    "missing-queue-config",
                    "--principal",
                    "1",
                    "--library",
                    "1",
                    "--after-job",
                    after,
                    "--limit",
                    limit,
                ]
                .into_iter()
                .map(Into::into)
                .collect();
                assert!(matches!(
                    execute(&args, &mut Vec::new(), NeverRead, false, false),
                    Err(Failure::Content(NativeContentError::InvalidInput))
                ));
            }
        }
        let args: Vec<OsString> = [
            "list-http",
            "--config",
            "missing-queue-config",
            "--principal",
            "1",
            "--library",
            "1",
            "--limit",
            "1",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert!(matches!(
            execute(&args, &mut Vec::new(), NeverRead, false, false),
            Err(Failure::Usage)
        ));
    }
    #[test]
    fn source_policy_grammar_ids_and_bounds_precede_config_or_input_access() {
        for command in ["list-source-cooldowns", "clear-source-cooldown"] {
            let base = |id: &str, bound: &str| -> Vec<OsString> {
                vec![
                    command.into(),
                    "--config".into(),
                    "missing-sensitive-config".into(),
                    if command == "list-source-cooldowns" {
                        "--after-cooldown"
                    } else {
                        "--cooldown"
                    }
                    .into(),
                    id.into(),
                    if command == "list-source-cooldowns" {
                        "--limit"
                    } else {
                        "--expected-revision"
                    }
                    .into(),
                    bound.into(),
                ]
            };
            let canonical = "00000000000000000000000000000001";
            for id in [
                "",
                "00000000000000000000000000000000",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                "../other",
                "00000000000000000000000000000001\n",
            ] {
                assert!(matches!(
                    execute(&base(id, "1"), &mut Vec::new(), NeverRead, false, false),
                    Err(Failure::Content(NativeContentError::InvalidInput))
                ));
            }
            let mut bounds = vec!["0", "-1", "+1", "01", "1\n", "18446744073709551616"];
            if command == "list-source-cooldowns" {
                bounds.push("256");
            } else {
                bounds.extend(["9223372036854775807", "18446744073709551615"]);
            }
            for bound in bounds {
                assert!(matches!(
                    execute(
                        &base(canonical, bound),
                        &mut Vec::new(),
                        NeverRead,
                        false,
                        false
                    ),
                    Err(Failure::Content(NativeContentError::InvalidInput))
                ));
            }
            let valid = base(canonical, "1");
            assert!(matches!(
                execute(&valid, &mut Vec::new(), NeverRead, true, true),
                Err(Failure::Configuration(_))
            ));
            for position in [1, 3, 5] {
                let mut wrong = valid.clone();
                wrong[position] = "--unexpected".into();
                assert!(matches!(
                    execute(&wrong, &mut Vec::new(), NeverRead, false, false),
                    Err(Failure::Usage)
                ));
            }
            let mut extra = valid.clone();
            extra.push("--unexpected".into());
            assert!(matches!(
                execute(&extra, &mut Vec::new(), NeverRead, false, false),
                Err(Failure::Usage)
            ));
            assert!(matches!(
                execute(&valid[..6], &mut Vec::new(), NeverRead, false, false),
                Err(Failure::Usage)
            ));
            if command == "list-source-cooldowns" {
                assert!(matches!(
                    execute(&base("0", "255"), &mut Vec::new(), NeverRead, true, true),
                    Err(Failure::Configuration(_))
                ));
            } else {
                assert!(matches!(
                    execute(&base("0", "1"), &mut Vec::new(), NeverRead, false, false),
                    Err(Failure::Content(NativeContentError::InvalidInput))
                ));
                assert!(matches!(
                    execute(
                        &base(canonical, "9223372036854775806"),
                        &mut Vec::new(),
                        NeverRead,
                        true,
                        true
                    ),
                    Err(Failure::Configuration(_))
                ));
            }
        }
    }
    fn args(command: &str, tail: &[&str]) -> Vec<OsString> {
        let mut result = vec![
            command.into(),
            "--config".into(),
            "missing-sensitive-config".into(),
            "--principal".into(),
            "1".into(),
            "--library".into(),
            "1".into(),
        ];
        result.extend(tail.iter().map(OsString::from));
        result
    }
    #[test]
    fn cancellation_grammar_and_ids_precede_configuration_and_input() {
        for id in [
            "0",
            "01",
            "-1",
            "+1",
            "1\n",
            "9223372036854775808",
            "18446744073709551616",
        ] {
            assert!(matches!(
                execute(
                    &args("cancel-http", &["--job", id]),
                    &mut Vec::new(),
                    NeverRead,
                    true,
                    true
                ),
                Err(Failure::Content(NativeContentError::InvalidInput))
            ));
        }
        for tail in [
            &[][..],
            &["--job"],
            &["--asset", "1"],
            &["--job", "1", "extra"],
        ] {
            assert!(matches!(
                execute(
                    &args("cancel-http", tail),
                    &mut Vec::new(),
                    NeverRead,
                    true,
                    true
                ),
                Err(Failure::Usage)
            ));
        }
        for id in ["1", "9223372036854775807"] {
            assert!(matches!(
                execute(
                    &args("cancel-http", &["--job", id]),
                    &mut Vec::new(),
                    NeverRead,
                    true,
                    true
                ),
                Err(Failure::Configuration(_))
            ));
        }
    }
    #[test]
    fn cancellation_output_loss_preserves_the_commit_and_allows_same_job_replay() {
        use std::num::{NonZeroU16, NonZeroU32};
        use taviolo_runtime::persistence::{
            acquisitions::HttpAcquisitionRequest,
            local_authority::{ProvisioningKey, provision_local_scope},
            store::StoreOwner,
        };
        struct RejectOutput;
        impl Write for RejectOutput {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("synthetic output failure"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("operator.json");
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            &config_path,
            serde_json::to_vec(&serde_json::json!({
                "schema_version":1,"state_root":root,"max_parallelism":1,
            }))
            .unwrap(),
        )
        .unwrap();
        let config = BootstrapConfig::from_file(&config_path).unwrap();
        let scope = provision_local_scope(&root, &ProvisioningKey::parse("cancel-output").unwrap())
            .unwrap();
        native::set_download_grant(&config, scope, true).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
        let job = runtime.block_on(async {
            let record = owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("output-job").unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/no-network".into()).unwrap(),
                        256,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(4).unwrap(),
                )
                .await
                .unwrap()
                .record;
            owner.shutdown().await.unwrap();
            record.id
        });
        let arguments: Vec<OsString> = vec![
            "cancel-http".into(),
            "--config".into(),
            config_path.as_os_str().to_owned(),
            "--principal".into(),
            scope.principal.0.to_string().into(),
            "--library".into(),
            scope.library.0.to_string().into(),
            "--job".into(),
            job.get().to_string().into(),
        ];
        assert!(matches!(
            execute(&arguments, &mut RejectOutput, NeverRead, true, true),
            Err(Failure::Content(NativeContentError::Output))
        ));
        let committed = native::inspect_http(&config, scope, job).unwrap().unwrap();
        assert_eq!(format!("{:?}", committed.snapshot.state), "Cancelled");
        assert_eq!(committed.snapshot.attempts, 0);
        let mut output = Vec::new();
        assert!(execute(&arguments, &mut output, NeverRead, true, true).is_ok());
        assert_eq!(
            native::inspect_http(&config, scope, job).unwrap(),
            Some(committed)
        );
        assert!(
            String::from_utf8(output)
                .unwrap()
                .contains("state Cancelled, attempts 0")
        );
    }
    #[test]
    fn cleanup_selectors_and_grammar_fail_before_config_or_input() {
        for command in ["list-retained-partials", "cleanup-retained-partial"] {
            let base = |id: &str| {
                let mut values: Vec<OsString> = vec![
                    command.into(),
                    "--config".into(),
                    "missing-sensitive-config".into(),
                    if command == "list-retained-partials" {
                        "--after-stage"
                    } else {
                        "--stage"
                    }
                    .into(),
                    id.into(),
                ];
                if command == "list-retained-partials" {
                    values.extend([OsString::from("--limit"), "1".into()]);
                }
                values
            };
            for id in [
                "",
                "00",
                "00000000000000000000000000000000",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                "../staging",
                "00000000000000000000000000000001\n",
            ] {
                assert!(matches!(
                    execute(&base(id), &mut Vec::new(), NeverRead, false, false),
                    Err(Failure::Content(NativeContentError::InvalidInput))
                ));
            }
            let valid = base("00000000000000000000000000000001");
            assert!(matches!(
                execute(&valid, &mut Vec::new(), NeverRead, true, true),
                Err(Failure::Configuration(_))
            ));
            for position in [1, 3] {
                let mut wrong = valid.clone();
                wrong[position] = "--unexpected".into();
                assert!(matches!(
                    execute(&wrong, &mut Vec::new(), NeverRead, false, false),
                    Err(Failure::Usage)
                ));
            }
            let mut extra = valid;
            extra.push("--unexpected".into());
            assert!(matches!(
                execute(&extra, &mut Vec::new(), NeverRead, false, false),
                Err(Failure::Usage)
            ));
            if command == "list-retained-partials" {
                for limit in ["0", "256", "01", "-1", "+1", "1\n"] {
                    let mut values = base("0");
                    values[6] = limit.into();
                    assert!(matches!(
                        execute(&values, &mut Vec::new(), NeverRead, false, false),
                        Err(Failure::Content(NativeContentError::InvalidInput))
                    ));
                }
            } else {
                assert!(matches!(
                    execute(&base("0"), &mut Vec::new(), NeverRead, false, false),
                    Err(Failure::Content(NativeContentError::InvalidInput))
                ));
            }
        }
    }
    #[test]
    fn recovery_grammar_and_bounds_fail_before_config_or_secret_input() {
        let base = |command: &str| {
            vec![
                OsString::from(command),
                "--config".into(),
                "missing-sensitive-config".into(),
                "--after-job".into(),
                "0".into(),
                "--limit".into(),
                "8".into(),
            ]
        };
        for command in [
            "recover-http-partials",
            "retry-http-partials",
            "recover-prepared-assets",
        ] {
            for (index, value) in [
                (4, "-1"),
                (4, "01"),
                (4, "9223372036854775808"),
                (6, "0"),
                (6, "256"),
                (6, "08"),
            ] {
                let mut arguments = base(command);
                arguments[index] = value.into();
                if command == "retry-http-partials" {
                    arguments.extend([OsString::from("--not-before"), "0".into()]);
                }
                assert!(matches!(
                    execute(&arguments, &mut Vec::new(), NeverRead, false, false),
                    Err(Failure::Content(NativeContentError::InvalidInput))
                ));
            }
        }
        for value in ["-1", "+1", "01", "9223372036854775808", "1\n", ""] {
            let mut arguments = base("retry-http-partials");
            arguments.extend([OsString::from("--not-before"), value.into()]);
            assert!(matches!(
                execute(&arguments, &mut Vec::new(), NeverRead, false, false),
                Err(Failure::Content(NativeContentError::InvalidInput))
            ));
        }
        for command in ["recover-http-partials", "recover-prepared-assets"] {
            let mut arguments = base(command);
            arguments.push("--unexpected".into());
            assert!(matches!(
                execute(&arguments, &mut Vec::new(), NeverRead, false, false),
                Err(Failure::Usage)
            ));
        }
        for command in [
            "recover-http-partials",
            "retry-http-partials",
            "recover-prepared-assets",
        ] {
            let mut arguments = base(command);
            if command == "retry-http-partials" {
                arguments.extend([OsString::from("--not-before"), "0".into()]);
            }
            assert!(matches!(
                execute(&arguments, &mut Vec::new(), NeverRead, true, true),
                Err(Failure::Configuration(_))
            ));
        }
    }
    #[test]
    fn terminal_url_and_binary_output_fail_before_input_or_config() {
        let arguments = args(
            "fetch-http",
            &[
                "--request-key",
                "key",
                "--max-bytes",
                "10",
                "--max-temp-bytes",
                "20",
            ],
        );
        assert!(matches!(
            execute(&arguments, &mut Vec::new(), NeverRead, true, false),
            Err(Failure::Content(NativeContentError::InputTerminal))
        ));
        assert!(matches!(
            execute(
                &args("read-asset", &["--asset", "1"]),
                &mut Vec::new(),
                NeverRead,
                true,
                true
            ),
            Err(Failure::Content(NativeContentError::OutputTerminal))
        ));
    }
    #[test]
    fn invalid_bounds_keys_pins_and_grammar_do_not_read_secret_input() {
        for tail in [
            vec![
                "--request-key",
                "bad key",
                "--max-bytes",
                "10",
                "--max-temp-bytes",
                "20",
            ],
            vec![
                "--request-key",
                "key",
                "--max-bytes",
                "11",
                "--max-temp-bytes",
                "10",
            ],
            vec![
                "--request-key",
                "key",
                "--max-bytes",
                "010",
                "--max-temp-bytes",
                "20",
            ],
            vec![
                "--request-key",
                "key",
                "--max-bytes",
                "10",
                "--max-temp-bytes",
                "20",
                "--pin-origin",
                "http://host.test/private?secret=value",
                "--pin-address",
                "127.0.0.1",
            ],
            vec![
                "--request-key",
                "key",
                "--max-bytes",
                "10",
                "--max-temp-bytes",
                "20",
                "--pin-origin",
                "http://host.test",
                "--pin-address",
                "169.254.169.254",
            ],
            vec![
                "--request-key",
                "key",
                "--max-bytes",
                "10",
                "--max-temp-bytes",
                "20",
                "--unexpected",
            ],
        ] {
            assert!(
                execute(
                    &args("fetch-http", &tail),
                    &mut Vec::new(),
                    NeverRead,
                    false,
                    false
                )
                .is_err()
            );
        }
    }
}
