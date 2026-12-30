//! An actual stopped XML observation participates in the caller's held review transaction.
use super::*;
use crate::persistence::{StateAuthority, acquisitions::opds12_review_fixture, store::StoreOwner};
use sqlx::{ConnectOptions, Connection};

#[test]
fn caller_held_xml_identity_review_rolls_back_all_effects_and_retries_through_the_existing_owner() {
    let (root, scope, input) = opds12_review_fixture();
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let trial = runtime.block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new().filename(authority.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema", "OFF").connect().await.unwrap();
        let scope = Scope::new(scope.principal, scope.library, true).unwrap();
        let mut sources = SourceRuntime::new(authority.root());
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let before: (i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds12_identity_reviews),(SELECT count(*) FROM recurring_opds12_pages),(SELECT count(*) FROM recurring_observations),(SELECT count(*) FROM acquisition_jobs)").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(before.0, 0);
        let saved = reviews::record(&mut tx, &mut sources, scope, input).await.unwrap();
        assert!(!saved.replayed); assert_eq!(saved.record.original_kind, Opds12OriginalIdentityKind::Missing);
        let during: (i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds12_identity_reviews),(SELECT count(*) FROM recurring_opds12_pages),(SELECT count(*) FROM recurring_observations),(SELECT count(*) FROM acquisition_jobs)").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(during, (1,before.1,before.2,before.3));
        assert!(reviews::record(&mut tx, &mut sources, scope, input).await.unwrap().replayed);
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());
        tx.rollback().await.unwrap();
        let after: (i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds12_identity_reviews),(SELECT count(*) FROM recurring_opds12_pages),(SELECT count(*) FROM recurring_observations),(SELECT count(*) FROM acquisition_jobs)").fetch_one(&mut c).await.unwrap();
        assert_eq!(after,before); drop(sources); c.close().await.unwrap(); saved.record
    });
    drop(authority);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime.block_on(async {
        let saved = owner
            .client()
            .review_recurring_opds12_identity(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.record.identity, trial.identity);
        assert_eq!(saved.record.document, trial.document);
        assert_eq!(saved.record.original_kind, trial.original_kind);
        assert_eq!(
            owner
                .client()
                .review_recurring_opds12_identity(scope.principal, scope.library, true, input)
                .await
                .unwrap()
                .record,
            saved.record
        );
        owner.shutdown().await.unwrap();
    });
}
