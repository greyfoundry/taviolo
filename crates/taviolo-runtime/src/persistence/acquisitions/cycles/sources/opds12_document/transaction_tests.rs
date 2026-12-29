use super::*;
use crate::{
    adapters::sources::opds::Opds12Limits,
    persistence::{
        StateAuthority,
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use sqlx::{ConnectOptions, Connection};
use std::num::NonZeroU16;
use taviolo_core::security::Action;

#[test]
fn complete_document_parts_acknowledgement_and_head_remain_in_the_callers_held_transaction() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("held-document-custody").unwrap(),
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let configuration = rt.block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("held-document").unwrap(),
                &DiscoverySourceIdentifier::parse("held-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let configuration = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                Opds12SourceConfigurationInput {
                    document: SourceUri::from_owned(
                        "https://owned.example.test/document.xml".into(),
                    )
                    .unwrap(),
                    limits: Opds12Limits::new(crate::adapters::sources::opds::Opds12Bounds {
                        bytes: 65536,
                        entries: 64,
                        depth: 16,
                        text: 16384,
                        links: 32,
                        events: 8192,
                        attributes: 32,
                        namespaces: 256,
                    })
                    .unwrap(),
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        owner.shutdown().await.unwrap();
        configuration
    });
    let input = || {
        Opds12DocumentInput::new(configuration,SourceUri::from_owned("https://owned.example.test/supplied.xml".into()).unwrap(),{
        let mut bytes=br#"<feed xmlns="http://www.w3.org/2005/Atom"><title>held original</title></feed>"#.to_vec();bytes.resize(8193,b' ');bytes
    }).unwrap()
    };
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    rt.block_on(async {
        let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();
        let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();let mut runtime=SourceRuntime::new(guard.root());let context=Scope::new(scope.principal,scope.library,true).unwrap();
        let saved=match apply(&mut tx,&mut runtime,DocumentOperation::Record { scope:context,expected:0,input:input() }).await.unwrap() { DocumentOutcome::Saved(v)=>v,_=>panic!("missing held document") };
        let resolved=match apply(&mut tx,&mut runtime,DocumentOperation::Resolve { scope:context,reference:saved.document.reference }).await.unwrap() { DocumentOutcome::Resolved(Some(v))=>v,_=>panic!("missing uncommitted original document") };
        assert_eq!(resolved.private_bytes(),&*input().bytes);assert_eq!(resolved.record,saved.document);
        let counts:(i64,i64,i64,i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM discovery_opds12_documents),(SELECT count(*) FROM discovery_opds12_document_parts),(SELECT count(*) FROM discovery_opds12_document_completions),(SELECT count(*) FROM discovery_opds12_document_heads),(SELECT count(*) FROM recurring_pages),(SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM acquisition_inputs)").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(counts,(1,3,1,1,0,0,0));assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());
        assert!(StateAuthority::try_acquire(root.path()).is_err());tx.rollback().await.unwrap();drop(runtime);c.close().await.unwrap();
    });
    drop(guard);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_opds12_document_head(
                scope.principal,
                scope.library,
                true,
                configuration.source
            )
            .await
            .unwrap()
            .is_none()
        );
        let saved = c
            .record_supplied_opds12_document(scope.principal, scope.library, true, 0, input())
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.document.reference.revision.get(), 1);
        owner.shutdown().await.unwrap();
    });
}
