//! Owned native transaction fault fixtures, with normal configured reads and positive stop.
use super::*;
use sqlx::{ConnectOptions, Connection};
use taviolo_runtime::persistence::acquisitions::{Opds12RunClaimDecision, Opds12RunDeferReason};

pub(super) fn sql(root: &std::path::Path, statement: &str) {
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::QueryBuilder::<sqlx::Sqlite>::new(statement.to_owned())
            .build()
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
}
fn counts(root: &std::path::Path) -> (i64, i64, i64, i64, i64, i64, i64, i64) {
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.join("state.sqlite3"))
            .foreign_keys(true)
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let rows=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds12_dispatches),(SELECT count(*) FROM recurring_opds12_dispatch_links),(SELECT count(*) FROM discovery_opds12_documents),(SELECT count(*) FROM discovery_opds12_document_parts),(SELECT count(*) FROM discovery_opds12_document_completions),(SELECT count(*) FROM recurring_opds12_observations),(SELECT count(*) FROM recurring_opds12_observation_links),(SELECT count(*) FROM recurring_opds12_attempts WHERE active_run_id IS NOT NULL)").fetch_one(&mut c).await.unwrap();
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        rows
    })
}

#[test]
fn rejected_or_ignored_owned_dispatch_stages_leave_no_io_or_partial_context_and_same_original_claim_can_start_once()
 {
    for (table, event, condition) in [
        ("recurring_opds12_dispatches", "INSERT", "1"),
        (
            "recurring_opds12_attempts",
            "UPDATE",
            "NEW.dispatched_at IS NOT NULL",
        ),
        ("recurring_opds12_dispatch_links", "INSERT", "1"),
    ] {
        for action in ["IGNORE", "ABORT,'owned dispatch fixture rejection'"] {
            let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
            let origin = format!(
                "http://owned-opds12-dispatch.test:{}",
                network.address.port()
            );
            let (f, run, input) = prepare(
                &format!("{origin}/catalog"),
                Opds12RunFailureDisposition::Fail,
            );
            let http = source(&origin, network.address);
            sql(
                f.root.path(),
                &format!(
                    "CREATE TRIGGER owned_opds12_reject BEFORE {event} ON {table} WHEN {condition} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            assert!(
                http.observe_opds12_run(&f.owner, input)
                    .unwrap_err()
                    .record
                    .is_none()
            );
            assert!(network.requests().is_empty());
            assert_eq!(counts(f.root.path()), (0, 0, 0, 0, 0, 0, 0, 1));
            assert_eq!(
                block_on(f.owner.client().inspect_recurring_opds12_run_lease(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                ))
                .unwrap()
                .unwrap()
                .lease,
                input.lease
            );
            sql(f.root.path(), "DROP TRIGGER owned_opds12_reject;");
            assert_eq!(
                http.observe_opds12_run(&f.owner, input).unwrap().run.state,
                JobState::Completed
            );
            assert_eq!(network.requests().len(), 1);
            http.shutdown().unwrap();
            network.close();
            block_on(f.owner.shutdown()).unwrap();
        }
    }
}

fn stopped_fault(statement: &str) {
    // Three bounded comments span native parts without exceeding one XML text event.
    let comments = format!("<!--{}-->", "x".repeat(3000)).repeat(3);
    let body = std::str::from_utf8(BODY)
        .unwrap()
        .replace("</feed>", &format!("{comments}</feed>"))
        .into_bytes();
    assert!(body.len() > 8192 && body.len() < 16384);
    assert!(
        taviolo_runtime::adapters::sources::opds::parse_opds12(
            &body,
            "http://owned-opds12.test/catalog",
            limits().opds
        )
        .is_ok()
    );
    let network = HttpFixture::new(move |_| Reply::Raw(response(200, "", &body)));
    let origin = format!("http://owned-opds12-commit.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds12RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let key = std::fs::read(f.root.path().join("acquisition.key")).unwrap();
    sql(f.root.path(), statement);
    assert!(
        http.observe_opds12_run(&f.owner, input)
            .unwrap_err()
            .record
            .is_none()
    );
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    assert_eq!(counts(f.root.path()), (1, 1, 0, 0, 0, 0, 0, 1));
    block_on(async {
        let c = f.owner.client();
        assert!(
            c.inspect_recurring_opds12_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                run.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap()
                .record
                .attempts,
            1
        );
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::AlreadyHeld)
        ));
        assert!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::MIN
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
    });
    assert!(http.observe_opds12_run(&f.owner, input).is_err());
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    sql(f.root.path(), "DROP TRIGGER owned_opds12_reject;");
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.recover_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                NonZeroU8::MIN
            )
            .await
            .unwrap()
            .len(),
            1
        );
        let retired = c
            .reconcile_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                input.lease,
                Opds12RunFailureDisposition::Fail,
            )
            .await
            .unwrap();
        assert_eq!(retired.state, JobState::Failed);
        assert_eq!(retired.attempts, 1);
        assert_eq!(
            c.reconcile_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                input.lease,
                Opds12RunFailureDisposition::Fail
            )
            .await
            .unwrap(),
            retired
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(
        std::fs::read(f.root.path().join("acquisition.key")).unwrap(),
        key
    );
    assert_eq!(counts(f.root.path()), (1, 1, 0, 0, 0, 0, 0, 0));
}

#[test]
fn rejected_or_ignored_stopped_observation_stages_rollback_full_catalog_and_success_while_original_dispatched_lease_stays_held()
 {
    for (table, event, condition) in [
        ("discovery_opds12_documents", "INSERT", "1"),
        ("discovery_opds12_document_parts", "INSERT", "1"),
        ("discovery_opds12_document_completions", "INSERT", "1"),
        ("discovery_opds12_document_heads", "INSERT", "1"),
        ("recurring_opds12_observations", "INSERT", "1"),
        ("recurring_opds12_observation_links", "INSERT", "1"),
        (
            "recurring_opds12_attempts",
            "UPDATE",
            "NEW.stopped_at IS NOT NULL",
        ),
        ("recurring_opds12_runs", "UPDATE", "NEW.phase=4"),
    ] {
        for action in [
            "IGNORE",
            "ABORT,'owned stopped observation fixture rejection'",
        ] {
            stopped_fault(&format!(
                "CREATE TRIGGER owned_opds12_reject BEFORE {event} ON {table} WHEN {condition} BEGIN SELECT RAISE({action}); END;"
            ));
        }
    }
}

#[test]
fn actual_stopped_opds12_observation_with_a_deferred_commit_failure_retains_no_catalog_or_false_success()
 {
    stopped_fault(
        "CREATE TABLE owned_opds12_commit_failure(id INTEGER REFERENCES authority_principals(id) DEFERRABLE INITIALLY DEFERRED) STRICT;CREATE TRIGGER owned_opds12_reject AFTER INSERT ON recurring_opds12_observations BEGIN INSERT INTO owned_opds12_commit_failure VALUES(9223372036854775807); END;",
    );
}

#[test]
fn unacknowledged_actual_response_feedback_keeps_the_original_dispatched_lease_uncertain_and_rolls_back_every_policy_companion()
 {
    for action in ["IGNORE", "ABORT,'owned feedback fixture rejection'"] {
        let network = HttpFixture::new(|_| Reply::Raw(response(429, "Retry-After: 120\r\n", b"")));
        let origin = format!(
            "http://owned-opds12-feedback-ack.test:{}",
            network.address.port()
        );
        let (f, run, input) = prepare(
            &format!("{origin}/catalog"),
            Opds12RunFailureDisposition::Fail,
        );
        let http = source(&origin, network.address);
        sql(
            f.root.path(),
            &format!(
                "CREATE TRIGGER owned_opds12_reject BEFORE INSERT ON recurring_opds12_cooldown_events BEGIN SELECT RAISE({action}); END;"
            ),
        );
        assert!(
            http.observe_opds12_run(&f.owner, input)
                .unwrap_err()
                .record
                .is_none()
        );
        assert_eq!(network.requests().len(), 1);
        assert_eq!(counts(f.root.path()), (1, 1, 0, 0, 0, 0, 0, 1));
        block_on(async {
            let c = f.owner.client();
            assert!(
                c.inspect_recurring_opds12_cooldown(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.configuration.reference.source
                )
                .await
                .unwrap()
                .is_none()
            );
            assert!(
                c.list_opds12_host_cooldowns(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    None,
                    NonZeroU8::MIN
                )
                .await
                .unwrap()
                .entries
                .is_empty()
            );
            assert!(
                c.inspect_recurring_opds12_run_lease(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .is_some()
            );
            assert!(
                c.reconcile_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    input.lease,
                    Opds12RunFailureDisposition::Fail
                )
                .await
                .is_err()
            );
        });
        http.shutdown().unwrap();
        network.close();
        sql(f.root.path(), "DROP TRIGGER owned_opds12_reject;");
        block_on(f.owner.shutdown()).unwrap();
        let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.recover_recurring_opds12_runs(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    NonZeroU8::MIN
                )
                .await
                .unwrap()
                .len(),
                1
            );
            assert_eq!(
                c.reconcile_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    input.lease,
                    Opds12RunFailureDisposition::Fail
                )
                .await
                .unwrap()
                .state,
                JobState::Failed
            );
            owner.shutdown().await.unwrap();
        });
    }
}
