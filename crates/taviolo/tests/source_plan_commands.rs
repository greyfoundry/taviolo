use std::{
    io::{Read, Write},
    num::{NonZeroU8, NonZeroU16},
    process::{Command, Output, Stdio},
    time::Duration,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native,
    persistence::{
        acquisitions::*,
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use wait_timeout::ChildExt;
#[path = "support/source_plan_fixture.rs"]
mod support;
use support::Fixture;
fn finish(mut command: Command, input: &str, hold_stdin: bool) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    fn drain(stream: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stream.take(65537).read_to_end(&mut bytes).unwrap();
            assert!(bytes.len() <= 65536, "owned CLI output bound");
            bytes
        })
    }
    let out = drain(child.stdout.take().unwrap());
    let err = drain(child.stderr.take().unwrap());
    let mut writer = child.stdin.take().unwrap();
    writer.write_all(input.as_bytes()).unwrap();
    let writer = if hold_stdin {
        Some(writer)
    } else {
        drop(writer);
        None
    };
    if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
        drop(writer);
        let _ = out.join();
        let _ = err.join();
        panic!("source planning CLI fixture deadline")
    }
    drop(writer);
    let status = child.wait().unwrap();
    Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}
fn success(out: Output) -> String {
    assert_eq!(
        out.status.code(),
        Some(0),
        "source planning command succeeds"
    );
    assert!(out.stderr.is_empty());
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(!s.contains("owned-source-plan.test") && !s.contains("private-plan"));
    s
}
fn call_as(
    f: &Fixture,
    scope: ProvisionedScope,
    family: &str,
    operation: &str,
    mode: &str,
    body: &str,
) -> Output {
    let command = match operation {
        "bind" => format!("bind-{family}-source-schedule"),
        "inspect" => format!("inspect-{family}-source-schedule"),
        _ => format!("plan-next-{family}-source-run"),
    };
    let mut c = Command::new(env!("CARGO_BIN_EXE_taviolo"));
    c.arg(command)
        .arg("--config")
        .arg(&f.path)
        .arg("--principal")
        .arg(scope.principal.0.to_string())
        .arg("--library")
        .arg(scope.library.0.to_string());
    match operation {
        "bind" => {
            c.arg("--interest")
                .arg(f.interest.to_string())
                .arg("--schedule")
                .arg(f.schedule.schedule.get().to_string());
        }
        "inspect" => {
            c.arg("--interest").arg(f.interest.to_string());
        }
        _ => {
            c.arg("--mode").arg(mode);
        }
    }
    finish(c, body, operation != "plan")
}
fn call(f: &Fixture, family: &str, operation: &str, mode: &str, body: &str) -> String {
    success(call_as(f, f.scope, family, operation, mode, body))
}
fn failure(out: Output) {
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let text = String::from_utf8(out.stderr).unwrap();
    assert!(
        !text.contains("private-original")
            && !text.contains("private-plan-profile")
            && !text.contains("private-plan-interest")
    );
}
fn run_id(text: &str) -> u64 {
    text.split_once("planned: run ")
        .unwrap()
        .1
        .split(',')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}
fn exercise(family: &str, mode: &str) {
    let f = Fixture::new(family);
    let cfg = BootstrapConfig::from_file(&f.path).unwrap();
    assert!(call(&f, family, "inspect", mode, "").contains("found false"));
    let binding = call(&f, family, "bind", mode, "");
    assert!(binding.contains("replayed false"));
    assert!(call(&f, family, "bind", mode, "").contains("replayed true"));
    let inspected = call(&f, family, "inspect", mode, "");
    assert!(
        inspected.contains(&format!("interest {}", f.interest))
            && inspected.contains(&format!("schedule {}", f.schedule.schedule.get()))
    );
    let early = f.recipe(99, None, 1).to_string();
    assert!(call(&f, family, "plan", mode, &early).contains("due false"));
    assert!(
        native::inspect_interval_schedule(&cfg, f.scope, f.schedule)
            .unwrap()
            .unwrap()
            .last
            .is_none()
    );
    let body = f.recipe(100, None, 1).to_string();
    let first = call(&f, family, "plan", mode, &body);
    let original = run_id(&first);
    assert!(
        first.contains("replayed false")
            && first.contains("tick 0")
            && first.contains("configuration-revision 1")
            && first.contains("interest-revision 1")
            && first.contains("attempts 0")
            && first.contains("parallelism 2")
            && first.contains(&format!("mode {mode}"))
    );
    let opposite = if mode == "observe" {
        "pending-drain"
    } else {
        "observe"
    };
    failure(call_as(&f, f.scope, family, "plan", opposite, &body));
    f.revise_configuration(family, 1, "later");
    let alias_name = native::DiscoverySourceAliasNameInput::from_reader(
        br#"{"namespace":"source-plan-fixture","alias":"private-plan-alias"}"#.as_slice(),
    )
    .unwrap();
    native::revise_discovery_source_alias(&cfg, f.scope, &alias_name, 1, None, 60).unwrap();
    let old_retry = call(&f, family, "plan", mode, &body);
    assert_eq!(run_id(&old_retry), original);
    assert!(
        old_retry.contains("configuration-revision 1")
            && old_retry.contains("alias-revision 1")
            && old_retry.contains("replayed true")
    );
    let stale = f.recipe(160, Some(0), 1).to_string();
    failure(call_as(&f, f.scope, family, "plan", mode, &stale));
    assert_eq!(
        native::inspect_interval_schedule(&cfg, f.scope, f.schedule)
            .unwrap()
            .unwrap()
            .last
            .unwrap()
            .tick,
        0
    );
    let mut later = f.recipe(160, Some(0), 2);
    later["alias"] = serde_json::json!({"kind":"none"});
    let second = call(&f, family, "plan", mode, &later.to_string());
    let successor = run_id(&second);
    assert_ne!(successor, original);
    assert!(
        second.contains("tick 1")
            && second.contains("configuration-revision 2")
            && second.contains("alias none")
    );
    assert_eq!(run_id(&call(&f, family, "plan", mode, &body)), original);
    let mut no_due = f.recipe(160, Some(1), 2);
    no_due["alias"] = serde_json::json!({"kind":"none"});
    assert!(call(&f, family, "plan", mode, &no_due.to_string()).contains("due false"));
    assert_eq!(
        native::inspect_interval_schedule(&cfg, f.scope, f.schedule)
            .unwrap()
            .unwrap()
            .last
            .unwrap()
            .tick,
        1
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let owner = StoreOwner::open(&f.root, NonZeroU16::new(16).unwrap()).unwrap();
    let c = owner.client();
    macro_rules! verify {
        ($id:ident,$inspect:ident,$observation:ident,$kind:ident) => {{
            for (id, tick, revision, alias) in
                [(original, 0, 1, Some(f.alias)), (successor, 1, 2, None)]
            {
                let id = $id::from_u64(id).unwrap();
                let record = runtime
                    .block_on(c.$inspect(f.scope.principal, f.scope.library, true, id))
                    .unwrap()
                    .unwrap();
                assert_eq!(record.configuration.reference.source, f.source);
                assert_eq!(record.configuration.reference.revision.get(), revision);
                assert_eq!(record.trigger.occurrence.tick, tick);
                assert_eq!(record.trigger.occurrence.reference, f.schedule);
                assert_eq!(record.policy.binding.alias, alias);
                assert_eq!(record.attempts, 0);
                assert_eq!(
                    record.state,
                    JobState::Ready {
                        not_before: 100 + 60 * tick as i64
                    }
                );
                assert_eq!(record.trigger.cycle.admitted, 0);
                assert_eq!(
                    record.mode,
                    if mode == "observe" {
                        $kind::Observe
                    } else {
                        $kind::PendingDrain
                    }
                );
                assert!(
                    runtime
                        .block_on(c.$observation(f.scope.principal, f.scope.library, true, id))
                        .unwrap()
                        .is_none()
                );
            }
        }};
    }
    match family {
        "feed" => verify!(
            RecurringFeedRunId,
            inspect_recurring_feed_run,
            inspect_recurring_feed_run_observation,
            FeedRunMode
        ),
        "opds2" => verify!(
            RecurringOpds2RunId,
            inspect_recurring_opds2_run,
            inspect_recurring_opds2_run_observation,
            Opds2RunMode
        ),
        _ => verify!(
            RecurringOpds12RunId,
            inspect_recurring_opds12_run,
            inspect_recurring_opds12_run_observation,
            Opds12RunMode
        ),
    }
    runtime.block_on(owner.shutdown()).unwrap();
    assert!(
        native::list_http_jobs(&cfg, f.scope, None, NonZeroU8::MIN)
            .unwrap()
            .entries
            .is_empty()
    );
    let other = provision_local_scope(
        &f.root,
        &ProvisioningKey::parse("other-source-plan-scope").unwrap(),
    )
    .unwrap();
    native::set_download_grant(&cfg, other, true).unwrap();
    failure(call_as(&f, other, family, "bind", mode, ""));
    failure(call_as(&f, other, family, "plan", mode, &body));
    let foreign = call_as(&f, other, family, "inspect", mode, "");
    if foreign.status.success() {
        assert!(
            String::from_utf8(foreign.stdout)
                .unwrap()
                .contains("found false")
        );
    } else {
        assert!(foreign.stdout.is_empty());
    }
    native::set_download_grant(&cfg, f.scope, false).unwrap();
    failure(call_as(&f, f.scope, family, "bind", mode, ""));
    failure(call_as(&f, f.scope, family, "inspect", mode, ""));
    failure(call_as(&f, f.scope, family, "plan", mode, &body));
    native::set_download_grant(&cfg, f.scope, true).unwrap();
    assert_eq!(run_id(&call(&f, family, "plan", mode, &body)), original);
    assert!(
        native::list_http_jobs(&cfg, f.scope, None, NonZeroU8::MIN)
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn feed_observe_original_plan_replays_after_later_heads_without_work_admission() {
    exercise("feed", "observe")
}

#[test]
fn feed_pending_drain_original_plan_replays_after_later_heads_without_work_admission() {
    exercise("feed", "pending-drain")
}

#[test]
fn opds2_observe_original_plan_replays_after_later_heads_without_work_admission() {
    exercise("opds2", "observe")
}

#[test]
fn opds2_pending_drain_original_plan_replays_after_later_heads_without_work_admission() {
    exercise("opds2", "pending-drain")
}

#[test]
fn opds12_observe_original_plan_replays_after_later_heads_without_work_admission() {
    exercise("opds12", "observe")
}

#[test]
fn opds12_pending_drain_original_plan_replays_after_later_heads_without_work_admission() {
    exercise("opds12", "pending-drain")
}
