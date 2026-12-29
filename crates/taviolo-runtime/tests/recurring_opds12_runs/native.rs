use super::*;
use sqlx::{ConnectOptions, Connection};
use taviolo_runtime::persistence::{
    StateAuthority,
    acquisitions::{
        AcquisitionError, Opds12RunClaimDecision, Opds12RunClaimLimits,
        Opds12RunFailureDisposition, Opds12RunLease, RecurringOpds12RunInput,
        RecurringOpds12RunRecord,
    },
    local_authority::ProvisionedScope,
    store::RequestError,
};

fn limits() -> Opds12RunClaimLimits {
    Opds12RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: super::configuration("bounds").limits,
    }
}
fn raw(root: &std::path::Path, sql: &str) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
}
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    counts: Vec<i64>,
    sequences: Vec<(String, i64)>,
    positions: Vec<(i64, i64, i64)>,
    plans: Vec<String>,
    attempts: Vec<String>,
}
fn snapshot(root: &std::path::Path) -> Snapshot {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let mut counts = Vec::new();
        for table in [
            "interval_occurrences",
            "discovery_cycles",
            "recurring_cycle_policies",
            "recurring_opds12_schedule_bindings",
            "recurring_opds12_occurrence_links",
            "recurring_opds12_runs",
            "recurring_opds12_attempts",
            "recurring_feed_attempts",
            "acquisition_jobs",
            "acquisition_inputs",
            "discovery_pages",
            "recurring_observations",
            "recurring_item_charges",
        ] {
            counts.push(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("SELECT count(*) FROM {table}"))
                    .build_query_scalar()
                    .fetch_one(&mut c)
                    .await
                    .unwrap(),
            );
        }
        let sequences = sqlx::query_as("SELECT name,seq FROM sqlite_sequence ORDER BY name")
            .fetch_all(&mut c)
            .await
            .unwrap();
        let positions=sqlx::query_as("SELECT schedule_id,revision,last_tick FROM interval_positions ORDER BY schedule_id,revision").fetch_all(&mut c).await.unwrap();
        let plans=sqlx::query_scalar("SELECT quote(id)||'|'||quote(phase)||'|'||quote(attempts)||'|'||quote(cancel_requested)||'|'||quote(not_before)||'|'||quote(active_generation) FROM recurring_opds12_runs ORDER BY id").fetch_all(&mut c).await.unwrap();
        let attempts=sqlx::query_scalar("SELECT quote(run_id)||'|'||quote(generation)||'|'||hex(owner)||'|'||quote(observed_at)||'|'||quote(lease_until)||'|'||quote(dispatched_at)||'|'||quote(stopped_at)||'|'||hex(recovery_owner)||'|'||quote(recovery_failure)||'|'||quote(recovery_retry_at)||'|'||quote(result_phase)||'|'||quote(retry_at) FROM recurring_opds12_attempts ORDER BY run_id,generation").fetch_all(&mut c).await.unwrap();
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        Snapshot {
            counts,
            sequences,
            positions,
            plans,
            attempts,
        }
    })
}
#[derive(Clone, Copy, Debug)]
enum Stage {
    Plan,
    Claim,
    Retire,
}
struct Prepared {
    root: tempfile::TempDir,
    scope: ProvisionedScope,
    input: RecurringOpds12RunInput,
    run: Option<RecurringOpds12RunRecord>,
    lease: Option<Opds12RunLease>,
}
impl Prepared {
    fn new(stage: Stage) -> Self {
        let f = Fixture::new(IntervalCatchUp::All);
        let input = f.input(100);
        let (run, lease) = block_on(async {
            let c = f.owner.client();
            let run = if matches!(stage, Stage::Plan) {
                None
            } else {
                Some(
                    c.plan_next_recurring_opds12_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        input,
                    )
                    .await
                    .unwrap()
                    .unwrap()
                    .record,
                )
            };
            let lease = if matches!(stage, Stage::Retire) {
                let Opds12RunClaimDecision::Claimed(claim) = c
                    .claim_recurring_opds12_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        run.as_ref().unwrap().id,
                        limits(),
                    )
                    .await
                    .unwrap()
                else {
                    panic!("missing owned retirement fixture claim")
                };
                Some(claim.lease)
            } else {
                None
            };
            f.owner.shutdown().await.unwrap();
            (run, lease)
        });
        if matches!(stage, Stage::Retire) {
            let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            block_on(async {
                assert_eq!(
                    owner
                        .client()
                        .recover_recurring_opds12_runs(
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
                owner.shutdown().await.unwrap();
            });
        }
        Self {
            root: f.root,
            scope: f.scope,
            input,
            run,
            lease,
        }
    }
    async fn invoke(
        &self,
        c: &taviolo_runtime::persistence::store::StoreClient,
        stage: Stage,
    ) -> Result<(), RequestError<AcquisitionError>> {
        match stage {
            Stage::Plan => c
                .plan_next_recurring_opds12_run(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    self.input,
                )
                .await
                .map(|_| ()),
            Stage::Claim => c
                .claim_recurring_opds12_run(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    self.run.as_ref().unwrap().id,
                    limits(),
                )
                .await
                .map(|_| ()),
            Stage::Retire => c
                .reconcile_recurring_opds12_run(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    self.lease.unwrap(),
                    Opds12RunFailureDisposition::Fail,
                )
                .await
                .map(|_| ()),
        }
    }
    fn retry(&self, stage: Stage) {
        let owner = StoreOwner::open(self.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            let planned = c
                .plan_next_recurring_opds12_run(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    self.input,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(planned.replayed, !matches!(stage, Stage::Plan));
            assert_eq!(planned.record.id.get(), 1);
            assert_eq!(planned.record.trigger.cycle.id.get(), 1);
            if matches!(stage, Stage::Retire) {
                let retired = c
                    .reconcile_recurring_opds12_run(
                        self.scope.principal,
                        self.scope.library,
                        true,
                        self.lease.unwrap(),
                        Opds12RunFailureDisposition::Fail,
                    )
                    .await
                    .unwrap();
                assert_eq!(retired.state, JobState::Failed);
                assert_eq!(retired.attempts, 1);
                assert_eq!(
                    c.reconcile_recurring_opds12_run(
                        self.scope.principal,
                        self.scope.library,
                        true,
                        self.lease.unwrap(),
                        Opds12RunFailureDisposition::Fail
                    )
                    .await
                    .unwrap(),
                    retired
                );
            } else {
                let Opds12RunClaimDecision::Claimed(claim) = c
                    .claim_recurring_opds12_run(
                        self.scope.principal,
                        self.scope.library,
                        true,
                        planned.record.id,
                        limits(),
                    )
                    .await
                    .unwrap()
                else {
                    panic!("missing clean original claim after owned native rollback")
                };
                assert_eq!(claim.lease.attempt().generation.get(), 1);
            }
            assert!(
                c.list_http_acquisitions(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    None,
                    NonZeroU8::MIN
                )
                .await
                .unwrap()
                .entries
                .is_empty()
            );
            owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn opds12_refused_and_ignored_plan_claim_and_retirement_stages_rollback_positions_companions_and_identifiers()
 {
    for (stage, target) in [
        (Stage::Plan, "INSERT ON discovery_cycles"),
        (Stage::Plan, "INSERT ON interval_occurrences"),
        (Stage::Plan, "INSERT ON recurring_opds12_occurrence_links"),
        (Stage::Plan, "INSERT ON recurring_cycle_policies"),
        (Stage::Plan, "INSERT ON recurring_opds12_runs"),
        (Stage::Plan, "UPDATE ON interval_positions"),
        (
            Stage::Claim,
            "UPDATE ON recurring_opds12_runs WHEN NEW.phase=1 AND OLD.phase=0",
        ),
        (Stage::Claim, "INSERT ON recurring_opds12_attempts"),
        (
            Stage::Retire,
            "UPDATE ON recurring_opds12_attempts WHEN NEW.stopped_at IS NOT NULL",
        ),
        (
            Stage::Retire,
            "UPDATE ON recurring_opds12_runs WHEN NEW.phase IN(0,5,6)",
        ),
    ] {
        for ignore in [false, true] {
            let fixture = Prepared::new(stage);
            let before = snapshot(fixture.root.path());
            let action = if ignore {
                "IGNORE"
            } else {
                "ABORT,'owned OPDS stage fixture'"
            };
            raw(
                fixture.root.path(),
                &format!(
                    "CREATE TRIGGER owned_opds_stage BEFORE {target} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            let owner =
                StoreOwner::open(fixture.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            let result = block_on(fixture.invoke(&owner.client(), stage));
            assert!(
                matches!(
                    result,
                    Err(RequestError::Operation(
                        AcquisitionError::Storage | AcquisitionError::Integrity
                    ))
                ),
                "{stage:?}, {target}, ignore={ignore}: {result:?}"
            );
            block_on(owner.shutdown()).unwrap();
            assert_eq!(
                snapshot(fixture.root.path()),
                before,
                "{stage:?}, {target}, ignore={ignore}"
            );
            raw(fixture.root.path(), "DROP TRIGGER owned_opds_stage;");
            fixture.retry(stage);
        }
    }
}
#[test]
fn opds12_real_deferred_commit_failure_preserves_only_complete_original_plan_claim_or_retirement() {
    for (stage, target) in [
        (Stage::Plan, "INSERT ON recurring_opds12_runs"),
        (Stage::Claim, "INSERT ON recurring_opds12_attempts"),
        (
            Stage::Retire,
            "UPDATE ON recurring_opds12_attempts WHEN NEW.stopped_at IS NOT NULL",
        ),
    ] {
        let fixture = Prepared::new(stage);
        let before = snapshot(fixture.root.path());
        raw(
            fixture.root.path(),
            &format!(
                "CREATE TABLE owned_opds_commit(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER owned_opds_unknown AFTER {target} BEGIN INSERT INTO owned_opds_commit VALUES(9223372036854775807); END;"
            ),
        );
        let owner = StoreOwner::open(fixture.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        assert_eq!(
            block_on(fixture.invoke(&owner.client(), stage)).unwrap_err(),
            RequestError::Operation(AcquisitionError::OutcomeUnknown)
        );
        block_on(owner.shutdown()).unwrap();
        assert_eq!(snapshot(fixture.root.path()), before, "{stage:?}");
        raw(fixture.root.path(), "DROP TRIGGER owned_opds_unknown;");
        fixture.retry(stage);
    }
}

#[test]
fn opds12_native_ownership_history_is_retained_and_the_foundation_refuses_dispatch_success_pages_and_capture()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let run = block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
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
            Opds12RunClaimDecision::Claimed(_)
        ));
        f.owner.shutdown().await.unwrap();
        run
    });
    let before = snapshot(f.root.path());
    let guard = StateAuthority::try_acquire(f.root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for (statement,message) in [
            ("UPDATE recurring_opds12_runs SET configuration_revision=configuration_revision+1".to_owned(),"OPDS 1.2 run immutable plan"),
            ("UPDATE recurring_opds12_runs SET max_attempts=max_attempts+1".to_owned(),"OPDS 1.2 run immutable plan"),
            ("UPDATE recurring_opds12_attempts SET owner=zeroblob(16)".to_owned(),"OPDS 1.2 attempt retained fence"),
            ("UPDATE recurring_opds12_attempts SET dispatched_at=claimed_at,dispatch_failure=0".to_owned(),"OPDS 1.2 ownership foundation"),
            ("UPDATE recurring_opds12_attempts SET stopped_at=claimed_at,result_phase=4,retry_at=claimed_at,recovery_owner=owner,recovery_failure=0".to_owned(),"OPDS 1.2 ownership foundation"),
            (format!("INSERT INTO discovery_pages(cycle_id,sequence,page_key,observed_at,page_end,item_count) VALUES({},1,'owned-incomplete',100,1,0)",run.trigger.cycle.id.get()),"OPDS 1.2 ownership foundation has no completed observation"),
            (format!("INSERT INTO recurring_opds2_modes(cycle_id,source_id,kind,projected_cycle_id,recorded_at) VALUES({},{},1,NULL,100)",run.trigger.cycle.id.get(),run.configuration.reference.source.get()),"OPDS 1.2 ownership foundation has no completed projection"),
            (format!("INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) VALUES({},'owned-incomplete',1,1)",run.trigger.cycle.id.get()),"OPDS 1.2 ownership foundation has no managed capture"),
        ] {
            let error=sqlx::raw_sql(sqlx::AssertSqlSafe(statement.as_str())).execute(&mut c).await.unwrap_err();assert!(error.to_string().contains(message),"missing exact native ownership guard: {message}: {error}");
        }
        for table in [
            "recurring_opds12_schedule_bindings",
            "recurring_opds12_runs",
            "recurring_opds12_occurrence_links",
            "recurring_opds12_attempts",
        ] {
            for statement in [
                format!("DELETE FROM {table}"),
                format!("INSERT OR REPLACE INTO {table} SELECT * FROM {table}"),
            ] {
                assert!(
                    sqlx::raw_sql(sqlx::AssertSqlSafe(statement.as_str()))
                        .execute(&mut c)
                        .await
                        .is_err(),
                    "{statement}"
                );
            }
        }
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(snapshot(f.root.path()), before);
}
