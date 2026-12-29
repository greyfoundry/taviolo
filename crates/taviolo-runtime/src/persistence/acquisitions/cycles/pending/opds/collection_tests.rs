//! Actual owned collection fixture and caller-held native transaction acceptance.
use super::*;
use crate::persistence::acquisitions::{IntervalSchedulePosition, Opds2SourceConfigurationInput};
use crate::{
    persistence::{StateAuthority, store::StoreOwner},
    sources::http::{
        HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy, Opds2RunExecutionInput,
        PinnedOrigin,
    },
};
use sqlx::{ConnectOptions, Connection};
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
pub(in crate::persistence) fn opds_collection_fixture() -> (
    tempfile::TempDir,
    PrincipalId,
    LibraryId,
    super::super::super::opds_runs::RecurringOpds2RunRecord,
) {
    fixture(false)
}
pub(super) fn fixture(
    reviewed: bool,
) -> (
    tempfile::TempDir,
    PrincipalId,
    LibraryId,
    super::super::super::opds_runs::RecurringOpds2RunRecord,
) {
    let root = tempfile::tempdir().unwrap();
    crate::persistence::migrations::opds2_collection_upgrade::fixture(root.path());
    crate::persistence::prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let principal = PrincipalId(1);
    let library = LibraryId(1);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://owned-native-collection.test:{}", address.port());
    let body=br#"{"metadata":{"title":"Owned native collection"},"publications":[],"groups":[{"metadata":{"title":"Chosen original"},"publications":[{"metadata":{"title":"one","identifier":"urn:owned:native-collection:one"},"links":[{"href":"../one.bin","rel":"download"}]},{"metadata":{"title":"two","identifier":"urn:owned:native-collection:two"},"links":[{"href":"../two.bin","rel":"download"}]}]}],"links":[{"href":"./catalog.json","rel":"self","type":"application/opds+json"}]}"#;
    let mut original: serde_json::Value = serde_json::from_slice(body).unwrap();
    if reviewed {
        for publication in original["groups"][0]["publications"]
            .as_array_mut()
            .unwrap()
        {
            publication["metadata"]
                .as_object_mut()
                .unwrap()
                .remove("identifier");
        }
    }
    let reviewed_body;
    let body: &[u8] = if reviewed {
        reviewed_body = serde_json::to_vec(&original).unwrap();
        &reviewed_body
    } else {
        body
    };
    let response = [
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .as_bytes(),
        body,
    ]
    .concat();
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < deadline,
                        "owned collection accept deadline"
                    );
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("owned collection fixture accept: {e}"),
            }
        };
        // Accepted sockets may inherit the listener's nonblocking mode on Windows.
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut byte = [0];
        while !request.ends_with(b"\r\n\r\n") {
            assert!(request.len() < 8192);
            assert_eq!(stream.read(&mut byte).unwrap(), 1);
            request.push(byte[0]);
        }
        assert!(request.starts_with(b"GET /owned/catalog.json "));
        stream.write_all(&response).unwrap();
    });
    let (run, input) = block_on(async {
        let c = owner.client();
        let old = c
            .inspect_recurring_opds2_run(
                principal,
                library,
                true,
                super::super::super::opds_runs::RecurringOpds2RunId::from_u64(1).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        let configuration = c
            .revise_opds2_source_configuration(
                principal,
                library,
                true,
                old.configuration.reference.source,
                old.configuration.reference.revision.get(),
                Opds2SourceConfigurationInput {
                    document: SourceUri::from_owned(format!("{origin}/owned/catalog.json"))
                        .unwrap(),
                    limits: old.configuration.limits,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let run = c
            .plan_next_recurring_opds2_run(
                principal,
                library,
                true,
                super::super::super::opds_runs::RecurringOpds2RunInput {
                    schedule: old.trigger.occurrence.reference,
                    previous: Some(IntervalSchedulePosition {
                        reference: old.trigger.occurrence.reference,
                        tick: 1,
                    }),
                    observed_at: 220,
                    interest_revision: 1,
                    configuration,
                    alias: None,
                    context: old.policy.context,
                    adapter: old.adapter,
                    max_attempts: NonZeroU32::new(2).unwrap(),
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let limits = super::super::super::opds_runs::Opds2RunClaimLimits {
            max_active: NonZeroU16::MIN,
            lease_seconds: NonZeroU16::new(600).unwrap(),
            opds: old.configuration.limits,
        };
        let super::super::super::opds_runs::Opds2RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_run(principal, library, true, run.id, limits)
            .await
            .unwrap()
        else {
            panic!("owned native collection claim")
        };
        (
            run,
            Opds2RunExecutionInput {
                principal,
                library,
                lease: claim.lease,
                limits,
                on_failure: super::super::super::opds_runs::Opds2RunFailureDisposition::Fail,
            },
        )
    });
    let http = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[address.port()],
            vec![PinnedOrigin::new(&origin, &[address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::MIN,
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(10),
            1,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap();
    assert_eq!(
        http.observe_opds2_run(&owner, input).unwrap().run.id,
        run.id
    );
    http.shutdown().unwrap();
    server.join().unwrap();
    block_on(owner.shutdown()).unwrap();
    (root, principal, library, run)
}
#[test]
fn explicit_collection_projection_and_complete_structure_share_the_callers_held_transaction_and_rollback()
 {
    let (root, principal, library, run) = opds_collection_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let collection = Opds2Collection::Group(NonZeroU16::MIN);
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut runtime = SourceRuntime::new(guard.root());
        let scope = Scope::new(principal, library, true).unwrap();
        let result = super::super::super::opds_runs::apply(
            &mut tx,
            &mut runtime,
            super::super::super::opds_runs::Opds2RunOperation::ProjectCollection {
                scope,
                id: run.id,
                collection,
                eligibility: vec![DiscoveryEligibility::Eligible; 2],
            },
        )
        .await
        .unwrap();
        assert!(
            matches!(result,super::super::super::opds_runs::Opds2RunOutcome::Projected(v) if v.record.collection==collection && v.record.items.len()==2)
        );
        let counts:(i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM discovery_opds2_collection_maps),(SELECT count(*) FROM discovery_opds2_collection_members),(SELECT count(*) FROM discovery_opds2_collection_map_completions),(SELECT count(*) FROM recurring_opds2_collection_selections)").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(counts, (1, 2, 1, 1));
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut *tx)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        tx.rollback().await.unwrap();
        assert!(
            pages::metadata(&mut c, scope, run.trigger.cycle.id)
                .await
                .unwrap()
                .is_none()
        );
        let count:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM discovery_opds2_collection_maps)+(SELECT count(*) FROM discovery_opds2_collection_members)+(SELECT count(*) FROM discovery_opds2_collection_map_completions)+(SELECT count(*) FROM recurring_opds2_collection_selections)").fetch_one(&mut c).await.unwrap();
        assert_eq!(count, 0);
        c.close().await.unwrap();
    });
    drop(guard);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let result = block_on(owner.client().project_recurring_opds2_collection(
        principal,
        library,
        true,
        run.id,
        collection,
        vec![DiscoveryEligibility::Eligible; 2],
    ))
    .unwrap();
    assert!(!result.replayed);
    assert_eq!(result.record.items.len(), 2);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn original_collection_native_completion_and_selection_require_complete_companions_at_commit() {
    let (root, _, _, run) = opds_collection_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let (source,revision):(i64,i64)=sqlx::query_as("SELECT catalog_source,catalog_revision FROM recurring_opds2_observations WHERE run_id=?").bind(run.id.get() as i64).fetch_one(&mut c).await.unwrap();
        // The original map cannot be committed without its positive full completion.
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        sqlx::query("INSERT INTO discovery_opds2_collection_maps(source_id,revision) VALUES(?,?)")
            .bind(source)
            .bind(revision)
            .execute(&mut *tx)
            .await
            .unwrap();
        assert!(tx.commit().await.is_err());
        for missing_group in [false, true] {
            let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
            sqlx::query(
                "INSERT INTO discovery_opds2_collection_maps(source_id,revision) VALUES(?,?)",
            )
            .bind(source)
            .bind(revision)
            .execute(&mut *tx)
            .await
            .unwrap();
            sqlx::query("INSERT INTO discovery_opds2_collection_members(source_id,revision,ordinal,publication_count) VALUES(?,?,0,0)").bind(source).bind(revision).execute(&mut *tx).await.unwrap();
            if !missing_group {
                // A full set of positions with a partial selected collection is incomplete.
                sqlx::query("INSERT INTO discovery_opds2_collection_members(source_id,revision,ordinal,publication_count) VALUES(?,?,1,1)").bind(source).bind(revision).execute(&mut *tx).await.unwrap();
            }
            assert!(sqlx::query("INSERT INTO discovery_opds2_collection_map_completions(source_id,revision) VALUES(?,?)").bind(source).bind(revision).execute(&mut *tx).await.is_err());
            tx.rollback().await.unwrap();
        }
        // Even a complete original structure cannot acknowledge a selection without its page.
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        sqlx::query("INSERT INTO discovery_opds2_collection_maps(source_id,revision) VALUES(?,?)")
            .bind(source)
            .bind(revision)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO discovery_opds2_collection_members(source_id,revision,ordinal,publication_count) VALUES(?,?,0,0),(?,?,1,2)").bind(source).bind(revision).bind(source).bind(revision).execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO discovery_opds2_collection_map_completions(source_id,revision) VALUES(?,?)").bind(source).bind(revision).execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO recurring_opds2_collection_selections(cycle_id,run_id,source_id,revision,ordinal) VALUES(?,?,?,?,1)").bind(run.trigger.cycle.id.get() as i64).bind(run.id.get() as i64).bind(source).bind(revision).execute(&mut *tx).await.unwrap();
        assert!(tx.commit().await.is_err());
        let count:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM discovery_opds2_collection_maps)+(SELECT count(*) FROM discovery_opds2_collection_members)+(SELECT count(*) FROM discovery_opds2_collection_map_completions)+(SELECT count(*) FROM recurring_opds2_collection_selections)").fetch_one(&mut c).await.unwrap();
        assert_eq!(count, 0);
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
    });
}

pub(in crate::persistence) fn opds_review_fixture() -> (
    tempfile::TempDir,
    PrincipalId,
    LibraryId,
    super::super::super::opds_runs::RecurringOpds2RunRecord,
) {
    fixture(true)
}
