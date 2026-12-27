use super::*;
use crate::persistence::{
    StateAuthority,
    local_authority::{ProvisioningKey, provision_local_scope},
};
use sqlx::ConnectOptions;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
async fn fixture(root: &std::path::Path) -> (StateAuthority, SqliteConnection) {
    provision_local_scope(
        root,
        &ProvisioningKey::parse("session-dao-fixture").unwrap(),
    )
    .unwrap();
    let guard = StateAuthority::try_acquire(root).unwrap();
    let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(guard.root().join("state.sqlite3"))
        .foreign_keys(true)
        .connect()
        .await
        .unwrap();
    sqlx::query("INSERT INTO local_password_credentials VALUES(1,'user',1,1,?)")
        .bind("synthetic verifier placeholder for SQL-only fixtures")
        .execute(&mut connection)
        .await
        .unwrap();
    (guard, connection)
}
fn row(number: u32, issued_at: i64, expires_at: i64) -> SessionRow {
    SessionRow {
        id: format!("{number:022}"),
        binding: Binding {
            principal: 1,
            revision: 1,
            issued_at,
            expires_at,
        },
    }
}
async fn create(connection: &mut SqliteConnection, record: SessionRow, time: i64) {
    assert!(matches!(
        apply_at(connection, SessionOperation::Create(record), time)
            .await
            .unwrap(),
        SessionOutcome::Created
    ));
}

#[test]
fn normal_expiry_preserves_an_independent_live_session() {
    let root = tempfile::tempdir().unwrap();
    block_on(async {
        let (_guard, mut connection) = fixture(root.path()).await;
        create(&mut connection, row(1, 90, 100), 90).await;
        create(&mut connection, row(2, 90, 110), 90).await;
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(1, 90, 100).id),
                99
            )
            .await
            .unwrap(),
            SessionOutcome::Record(Some(_))
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(1, 90, 100).id),
                100
            )
            .await
            .unwrap(),
            SessionOutcome::Record(None)
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(2, 90, 110).id),
                100
            )
            .await
            .unwrap(),
            SessionOutcome::Record(Some(_))
        ));
        assert!(matches!(
            apply_at(&mut connection, SessionOperation::Prune, 110)
                .await
                .unwrap(),
            SessionOutcome::Pruned(1)
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(2, 90, 110).id),
                110
            )
            .await
            .unwrap(),
            SessionOutcome::Record(None)
        ));
        connection.close().await.unwrap();
    });
}

#[test]
fn expiry_boundary_and_observed_expiry_do_not_revive_after_clock_rollback() {
    let root = tempfile::tempdir().unwrap();
    block_on(async {
        let (_guard, mut connection) = fixture(root.path()).await;
        create(&mut connection, row(1, 90, 100), 90).await;
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(1, 90, 100).id),
                99
            )
            .await
            .unwrap(),
            SessionOutcome::Record(Some(_))
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Save(row(1, 90, 100)),
                100
            )
            .await
            .unwrap(),
            SessionOutcome::Saved(false)
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(1, 90, 100).id),
                90
            )
            .await
            .unwrap(),
            SessionOutcome::Record(None)
        ));
        create(&mut connection, row(2, 90, 100), 90).await;
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(2, 90, 100).id),
                89
            )
            .await
            .unwrap(),
            SessionOutcome::Record(None)
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(2, 90, 100).id),
                90
            )
            .await
            .unwrap(),
            SessionOutcome::Record(None)
        ));
        connection.close().await.unwrap();
    });
}

#[test]
fn creation_rechecks_generation_and_immutable_constraints_survive_direct_sql() {
    let root = tempfile::tempdir().unwrap();
    block_on(async {
        let (_guard, mut connection) = fixture(root.path()).await;
        create(&mut connection, row(1, 90, 100), 90).await;
        for sql in [
            "UPDATE local_authenticated_sessions SET expires_at=101",
            "UPDATE local_authenticated_sessions SET credential_revision=2",
            "UPDATE local_authenticated_sessions SET principal_id=2",
            "UPDATE local_authenticated_sessions SET session_id='2222222222222222222222'",
        ] {
            assert!(sqlx::query(sql).execute(&mut connection).await.is_err());
        }
        sqlx::query("UPDATE local_password_credentials SET revision=2")
            .execute(&mut connection)
            .await
            .unwrap();
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Create(row(2, 90, 100)),
                90
            )
            .await,
            Err(SessionError::Inactive)
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(1, 90, 100).id),
                90
            )
            .await
            .unwrap(),
            SessionOutcome::Record(None)
        ));
        connection.close().await.unwrap();
    });
}

#[test]
fn maintenance_and_global_capacity_are_bounded_without_active_eviction() {
    let root = tempfile::tempdir().unwrap();
    block_on(async {
        let (_guard, mut connection) = fixture(root.path()).await;
        // More than one maintenance batch; SQL-only fixtures are deliberately expired.
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut connection)
            .await
            .unwrap();
        for n in 0..130 {
            sqlx::query("INSERT INTO local_authenticated_sessions VALUES(?,1,1,0,10)")
                .bind(format!("{n:022}"))
                .execute(&mut connection)
                .await
                .unwrap();
        }
        sqlx::query("COMMIT")
            .execute(&mut connection)
            .await
            .unwrap();
        for expected in [64, 64, 2, 0] {
            assert!(
                matches!(apply_at(&mut connection,SessionOperation::Prune,10).await.unwrap(),SessionOutcome::Pruned(count) if count==expected)
            );
        }
        // Fill the exact global bound with live rows; production cannot evict them.
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut connection)
            .await
            .unwrap();
        for principal in 2..=129 {
            sqlx::query("INSERT INTO authority_principals(id) VALUES(?)")
                .bind(principal)
                .execute(&mut connection)
                .await
                .unwrap();
            sqlx::query("INSERT INTO local_password_credentials VALUES(?,?,1,1,?)")
                .bind(principal)
                .bind(format!("user{principal}"))
                .bind("synthetic verifier placeholder for SQL-only fixtures")
                .execute(&mut connection)
                .await
                .unwrap();
        }
        for n in 0..4096 {
            sqlx::query("INSERT INTO local_authenticated_sessions VALUES(?,?,1,90,100)")
                .bind(format!("{n:022}"))
                .bind(n / 32 + 1)
                .execute(&mut connection)
                .await
                .unwrap();
        }
        sqlx::query("COMMIT")
            .execute(&mut connection)
            .await
            .unwrap();
        let mut target = row(5000, 90, 100);
        target.binding.principal = 129;
        assert!(matches!(
            apply_at(&mut connection, SessionOperation::Create(target), 90).await,
            Err(SessionError::Capacity)
        ));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM local_authenticated_sessions")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(count, 4096);
        connection.close().await.unwrap();
    });
}

#[test]
fn ignored_insert_and_statement_failure_cannot_report_issued_sessions() {
    let root = tempfile::tempdir().unwrap();
    block_on(async {
        let (_guard, mut connection) = fixture(root.path()).await;
        sqlx::raw_sql("CREATE TRIGGER fixture_ignore_session BEFORE INSERT ON local_authenticated_sessions BEGIN SELECT RAISE(IGNORE); END;").execute(&mut connection).await.unwrap();
        let now = now().unwrap();
        assert!(matches!(
            apply(
                &mut connection,
                SessionOperation::Create(row(1, now, now + 60))
            )
            .await,
            Err(SessionError::Integrity)
        ));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM local_authenticated_sessions")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(count, 0);
        sqlx::raw_sql("DROP TRIGGER fixture_ignore_session; CREATE TRIGGER fixture_fail_session BEFORE INSERT ON local_authenticated_sessions BEGIN SELECT RAISE(ABORT,'synthetic SQL-only failure'); END;").execute(&mut connection).await.unwrap();
        assert!(matches!(
            apply(
                &mut connection,
                SessionOperation::Create(row(2, now, now + 60))
            )
            .await,
            Err(SessionError::Storage)
        ));
        connection.close().await.unwrap();
    });
}

#[test]
fn ignored_delete_never_confirms_logout_or_observed_expiry() {
    let root = tempfile::tempdir().unwrap();
    block_on(async {
        let (_guard, mut connection) = fixture(root.path()).await;
        create(&mut connection, row(1, 90, 100), 90).await;
        sqlx::raw_sql("CREATE TRIGGER fixture_ignore_delete BEFORE DELETE ON local_authenticated_sessions BEGIN SELECT RAISE(IGNORE); END;").execute(&mut connection).await.unwrap();
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Delete(row(1, 90, 100).id),
                90
            )
            .await,
            Err(SessionError::Integrity)
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(1, 90, 100).id),
                100
            )
            .await,
            Err(SessionError::Integrity)
        ));
        sqlx::raw_sql("DROP TRIGGER fixture_ignore_delete;")
            .execute(&mut connection)
            .await
            .unwrap();
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(1, 90, 100).id),
                100
            )
            .await
            .unwrap(),
            SessionOutcome::Record(None)
        ));
        assert!(matches!(
            apply_at(
                &mut connection,
                SessionOperation::Load(row(1, 90, 100).id),
                90
            )
            .await
            .unwrap(),
            SessionOutcome::Record(None)
        ));
        connection.close().await.unwrap();
    });
}
