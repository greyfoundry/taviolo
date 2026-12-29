use super::*;
use crate::persistence::{
    StateAuthority,
    local_authority::{ProvisioningKey, provision_local_scope},
    store::StoreOwner,
};
use sqlx::{ConnectOptions, Connection};
use std::num::NonZeroU16;
use taviolo_core::security::Action;

#[test]
fn opds12_configuration_and_head_share_the_callers_held_transaction_and_rollback_together() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("held-opds12-config").unwrap(),
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let source = rt.block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("held-opds12-account").unwrap(),
                &DiscoverySourceIdentifier::parse("held-opds12-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        owner.shutdown().await.unwrap();
        source
    });
    let input = || Opds12SourceConfigurationInput {
        document: SourceUri::from_owned("https://owned.example.test/held-opds12".into()).unwrap(),
        limits: Opds12Limits::new(crate::adapters::sources::opds::Opds12Bounds {
            bytes: 65536,
            entries: 64,
            depth: 16,
            text: 4096,
            links: 32,
            events: 8192,
            attributes: 32,
            namespaces: 256,
        })
        .unwrap(),
    };
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    rt.block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true).pragma("trusted_schema", "OFF").connect().await.unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut runtime = SourceRuntime::new(guard.root());
        let context = Scope::new(scope.principal, scope.library, true).unwrap();
        let saved = match apply(&mut tx, &mut runtime, Opds12Operation::Revise { scope: context, source, expected: 0, input: Box::new(input()) }).await.unwrap() {
            Opds12Outcome::Saved(v) => v, _ => panic!("missing held opds12 configuration"),
        };
        let resolved = match apply(&mut tx, &mut runtime, Opds12Operation::Resolve { scope: context, reference: saved.configuration.reference }).await.unwrap() {
            Opds12Outcome::Resolved(Some(v)) => v, _ => panic!("missing uncommitted original input"),
        };
        assert_eq!(resolved.document.expose_secret(), input().document.expose_secret());
        assert_eq!(resolved.configuration, saved.configuration);
        let counts: (i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM discovery_opds12_configurations),(SELECT count(*) FROM discovery_opds12_configuration_heads),(SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM acquisition_inputs)").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(counts, (1,1,0,0));
        assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        tx.rollback().await.unwrap();
        drop(runtime);
        c.close().await.unwrap();
    });
    drop(guard);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_opds12_source_configuration_head(
                scope.principal,
                scope.library,
                true,
                source
            )
            .await
            .unwrap()
            .is_none()
        );
        let saved = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input(),
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.configuration.reference.revision.get(), 1);
        owner.shutdown().await.unwrap();
    });
}
