use std::time::Duration;
use taviolo_runtime::execution::http::{
    HttpExecutionError, HttpExecutionEvent, HttpExecutionReport,
};

#[path = "support/useful_work.rs"]
mod measurement;
use measurement::{Case, Observations, run_case};

#[path = "support/http_source.rs"]
#[allow(dead_code)]
mod fixture;

#[test]
fn measurement_refuses_unbounded_or_overcommitted_fixture_configuration() {
    for (native, network, jobs, delay_ms) in [
        (0, 1, 4, 0),
        (5, 5, 4, 0),
        (2, 1, 4, 0),
        (1, 5, 4, 0),
        (1, 1, 0, 0),
        (1, 1, 65, 0),
        (1, 1, 4, 1001),
    ] {
        assert!(
            run_case(Case {
                native,
                network,
                jobs,
                delay_ms
            })
            .is_err()
        );
    }
}

#[test]
fn measured_work_requires_real_joined_transfers_and_source_offline_verification() {
    let result = run_case(Case {
        native: 2,
        network: 4,
        jobs: 4,
        delay_ms: 5,
    })
    .unwrap();
    assert_eq!(result["valid"], true, "{result}");
    assert_eq!(result["useful"], 4);
    assert_eq!(result["execution"]["claimed"], 4);
    assert_eq!(result["execution"]["failed"], 0);
    assert_eq!(result["execution"]["workers_started"], 2);
    assert_eq!(result["network_requests"], 4);
    assert_eq!(result["offline_verified_bytes"], 65536);
    assert_eq!(result["source_stopped_before_verification"], true);
    assert_eq!(result["store_closed"], true);
    assert_eq!(result["store_closed_before_offline_verification"], true);
    assert_eq!(result["verification_exclusive_authority"], true);
    assert!(result["successful_admission_to_finished_ms"].is_array());
    assert!(result["eligible_wait_ms"].is_null());
}

fn report() -> HttpExecutionReport {
    HttpExecutionReport {
        workers_started: 2,
        claimed: 2,
        stored: 2,
        ..Default::default()
    }
}
fn complete() -> Observations {
    let mut seen = Observations::new(&[1, 2], 2);
    seen.finished(1, true, Duration::from_millis(10));
    seen.finished(2, true, Duration::from_millis(20));
    seen.verified(1);
    seen.verified(2);
    seen
}

#[test]
fn duplicate_unknown_or_missing_completions_cannot_be_reported_as_useful_work() {
    for ids in [&[1, 1][..], &[1, 9], &[1]] {
        let mut seen = Observations::new(&[1, 2], 2);
        for &id in ids {
            seen.finished(id, true, Duration::from_millis(1));
            seen.verified(id);
        }
        assert!(seen.summarize(Some(&report())).is_err());
    }
    let mut seen = complete();
    seen.finished(1, true, Duration::from_millis(30));
    assert!(seen.summarize(Some(&report())).is_err());
}

#[test]
fn every_success_needs_its_own_offline_integrity_proof() {
    let mut seen = Observations::new(&[1, 2], 2);
    seen.finished(1, true, Duration::from_millis(10));
    seen.finished(2, true, Duration::from_millis(20));
    seen.verified(1);
    assert!(seen.summarize(Some(&report())).is_err());
}

#[test]
fn unjoined_faulted_or_inconsistent_runs_cannot_produce_a_successful_summary() {
    assert!(complete().summarize(None).is_err());
    let mut cases = Vec::new();
    let mut wrong = report();
    wrong.claimed = 3;
    cases.push(wrong);
    let mut wrong = report();
    wrong.failed = 1;
    cases.push(wrong);
    let mut wrong = report();
    wrong.workers_started = 3;
    cases.push(wrong);
    let mut wrong = report();
    wrong.fault = Some(HttpExecutionError::WorkerFailed);
    cases.push(wrong);
    let mut wrong = report();
    wrong.undelivered.push(HttpExecutionEvent::AdmissionFailed {
        error: HttpExecutionError::OutputClosed,
    });
    cases.push(wrong);
    for wrong in cases {
        assert!(complete().summarize(Some(&wrong)).is_err());
    }
}

#[test]
fn failed_attempts_stay_in_the_denominator_and_out_of_useful_completions() {
    let mut seen = Observations::new(&[1, 2], 2);
    seen.finished(1, true, Duration::from_millis(10));
    seen.finished(2, false, Duration::from_millis(20));
    seen.verified(1);
    let mut run = report();
    run.stored = 1;
    run.failed = 1;
    let summary = seen.summarize(Some(&run)).unwrap();
    assert_eq!((summary.useful, summary.failed), (1, 1));
    seen.verified(2);
    assert!(seen.summarize(Some(&run)).is_err());
}

#[test]
fn successful_end_to_end_quantiles_use_observed_durations() {
    let mut seen = Observations::new(&[1, 2, 3, 4], 2);
    for (id, millis) in [(1, 1), (2, 4), (3, 2), (4, 100)] {
        seen.finished(id, true, Duration::from_millis(millis));
        seen.verified(id);
    }
    let mut run = report();
    run.claimed = 4;
    run.stored = 4;
    let summary = seen.summarize(Some(&run)).unwrap();
    assert_eq!(summary.useful, 4);
    assert_eq!(summary.end_to_end_ms, Some([2.0, 100.0, 100.0]));
}

#[test]
fn a_fully_failed_case_has_no_success_latency_samples() {
    let mut seen = Observations::new(&[1, 2], 2);
    seen.finished(1, false, Duration::from_millis(10));
    seen.finished(2, false, Duration::from_millis(20));
    let mut run = report();
    run.stored = 0;
    run.failed = 2;
    let summary = seen.summarize(Some(&run)).unwrap();
    assert_eq!((summary.useful, summary.failed), (0, 2));
    assert_eq!(summary.end_to_end_ms, None);
}

#[test]
#[ignore = "opt-in finite workload measurements; no performance threshold in ordinary CI"]
fn measure_native_useful_work() {
    let command = |program: &str, args: &[&str]| {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "measurement provenance command failed"
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let source = command("git", &["rev-parse", "HEAD"]);
    let tree = command("git", &["rev-parse", "HEAD^{tree}"]);
    for hash in [&source, &tree] {
        assert!(hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
    let clean = command(
        "git",
        &["status", "--porcelain", "--untracked-files=normal"],
    )
    .is_empty();
    println!(
        "{}",
        serde_json::json!({
            "schema": 1, "kind": "environment", "source": source, "tree": tree,
            "working_tree_clean": clean,
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "rustc": command("rustc", &["--version"]), "cargo": command("cargo", &["--version"]),
            "os": std::env::consts::OS, "architecture": std::env::consts::ARCH,
            "logical_cpus": std::thread::available_parallelism().ok().map(|count| count.get()),
            "cpu_tick_hz": if cfg!(target_os = "linux") { Some(command("getconf", &["CLK_TCK"])) } else { None },
            "scope": "synthetic loopback fixtures and fresh temporary local stores; no capacity or supported-platform claim",
            "quantiles": "nearest rank P50/P95/P99 of successful admitted-to-Finished observations; not eligible wait or service time",
        })
    );
    let mut failed_cases = 0;
    for repeat in 1..=2 {
        for delay_ms in [0, 40] {
            for (native, network) in [(1, 1), (1, 2), (1, 4), (2, 2), (2, 4), (4, 4)] {
                let mut result = run_case(Case {
                    native,
                    network,
                    jobs: 16,
                    delay_ms,
                })
                .unwrap();
                result["repeat"] = repeat.into();
                if result["valid"] != true
                    || result["useful"] != 16
                    || result["execution"]["failed"] != 0
                {
                    failed_cases += 1;
                }
                println!("{result}");
            }
        }
    }
    assert_eq!(failed_cases, 0, "retain every case, including failures");
}
