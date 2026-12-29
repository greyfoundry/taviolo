//! Native reviewed metadata shares the caller's held transaction with whole projection.
use super::*;
use crate::persistence::{StateAuthority, catalogue, store::StoreOwner};
use sqlx::{ConnectOptions, Connection};
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
#[test]
fn reviewed_identity_metadata_complete_map_and_projection_share_the_held_native_transaction_and_rollback_without_a_checkpoint()
 {
    let (root, principal, library, run) = collection_tests::fixture(true);
    let collection = Opds2Collection::Group(NonZeroU16::MIN);
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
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
        for ordinal in 1..=2 {
            let native = catalogue::register_on_connection(
                &mut tx,
                principal,
                library,
                true,
                run.configuration.reference.source,
                &SourceItemIdentifier::parse(&format!("urn:owned:review-held-{ordinal}")).unwrap(),
            )
            .await
            .unwrap();
            let saved = reviews::record(
                &mut tx,
                &mut runtime,
                scope,
                Opds2IdentityReviewInput {
                    run: run.id,
                    collection,
                    publication: NonZeroU16::new(ordinal).unwrap(),
                    identity: native.identity.id,
                },
            )
            .await
            .unwrap();
            assert!(!saved.replayed);
            assert!(
                pages::metadata(&mut tx, scope, run.trigger.cycle.id)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        let counts:(i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds2_identity_reviews),(SELECT count(*) FROM discovery_opds2_collection_map_completions),(SELECT count(*) FROM recurring_opds2_pages),(SELECT count(*) FROM acquisition_jobs)").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(counts, (2, 1, 1, 6));
        // The historical fixture has six completed jobs; review creates none.
        let catalog = match reviews::projected(
            &mut tx,
            scope,
            run.trigger.cycle.id,
            collection,
            NonZeroU16::MIN,
        )
        .await
        .unwrap()
        {
            Opds2ProjectedIdentityResolution::Reviewed(v) => v.catalog.reference,
            _ => panic!("review missing"),
        };
        let projected = pages::record_owned_collection(
            &mut tx,
            &mut runtime,
            scope,
            Opds2ProjectionInput {
                cycle: run.trigger.cycle.id,
                catalog,
                eligibility: vec![DiscoveryEligibility::Eligible; 2],
            },
            collection,
        )
        .await
        .unwrap();
        assert!(projected.record.items.iter().all(|v| matches!(
            v.identity_resolution,
            Opds2ProjectedIdentityResolution::Reviewed(_)
        )));
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut *tx)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        tx.rollback().await.unwrap();
        drop(runtime);
        let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds2_identity_reviews),(SELECT count(*) FROM discovery_opds2_collection_maps),(SELECT count(*) FROM recurring_opds2_pages)").fetch_one(&mut c).await.unwrap();
        assert_eq!(counts, (0, 0, 1));
        c.close().await.unwrap();
    });
    drop(guard);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert!(
            owner
                .client()
                .inspect_opds2_projection(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .is_none()
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn native_canonical_acknowledgement_requires_the_exact_reviewed_identity_and_matching_valid_acknowledgement_succeeds()
 {
    use super::super::pages as canonical;
    use crate::persistence::acquisitions::cycles::sources::opds_catalog as catalogs;
    let (root, principal, library, run) = collection_tests::fixture(true);
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for different in [true, false] {
            let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
            let mut runtime = SourceRuntime::new(guard.root());
            let scope = Scope::new(principal, library, true).unwrap();
            let collection = Opds2Collection::Group(NonZeroU16::MIN);
            let mut identities = Vec::new();
            let mut catalog = None;
            for ordinal in 1..=3 {
                let native = catalogue::register_on_connection(
                    &mut tx,
                    principal,
                    library,
                    true,
                    run.configuration.reference.source,
                    &SourceItemIdentifier::parse(&format!(
                        "urn:owned:native-reviewed-ack-{ordinal}"
                    ))
                    .unwrap(),
                )
                .await
                .unwrap();
                if ordinal <= 2 {
                    catalog = Some(
                        reviews::record(
                            &mut tx,
                            &mut runtime,
                            scope,
                            Opds2IdentityReviewInput {
                                run: run.id,
                                collection,
                                publication: NonZeroU16::new(ordinal).unwrap(),
                                identity: native.identity.id,
                            },
                        )
                        .await
                        .unwrap()
                        .record
                        .catalog,
                    );
                }
                identities.push(native.identity);
            }
            let catalog = catalog.unwrap();
            let raw = catalogs::resolve(&mut tx, &mut runtime, scope, catalog.reference)
                .await
                .unwrap()
                .unwrap();
            pages::bind_mode_inner(&mut tx, scope, run.trigger.cycle.id, 0)
                .await
                .unwrap();
            collections::record(&mut tx, scope, run.trigger.cycle.id, &raw, collection)
                .await
                .unwrap();
            sqlx::query("INSERT INTO recurring_opds2_pages(cycle_id,sequence,interest_id,catalog_source_id,catalog_revision,observation_count,recorded_at) VALUES(?,1,?,?,?,2,1)").bind(run.trigger.cycle.id.get() as i64).bind(run.policy.interest.interest.id.get() as i64).bind(catalog.reference.source.get() as i64).bind(catalog.reference.revision.get() as i64).execute(&mut *tx).await.unwrap();
            for ordinal in 1..=2 {
                sqlx::query("INSERT INTO recurring_opds2_items(cycle_id,sequence,ordinal,representation_count,publication_status) VALUES(?,1,?,1,0)").bind(run.trigger.cycle.id.get() as i64).bind(ordinal).execute(&mut *tx).await.unwrap();
            }
            let page = RecurringPageInput {
                cycle: run.trigger.cycle.id,
                key: DiscoveryPageKey::parse("owned-reviewed-ack").unwrap(),
                expected_previous: 0,
                observed_at: 1,
                end: DiscoveryPageEnd::Exhausted,
                items: vec![
                    RecurringPageItemInput {
                        identifier: identities[if different { 2 } else { 0 }].identifier.clone(),
                        eligibility: DiscoveryEligibility::Eligible,
                        published_at: None,
                    },
                    RecurringPageItemInput {
                        identifier: identities[1].identifier.clone(),
                        eligibility: DiscoveryEligibility::Eligible,
                        published_at: None,
                    },
                ],
            };
            let result = canonical::record(&mut tx, scope, page).await;
            if different {
                assert_eq!(result.unwrap_err(), AcquisitionError::Storage);
            } else {
                let saved = result.unwrap();
                assert_eq!(saved.page.observations[0].identity, identities[0].id);
                assert_eq!(saved.page.observations[1].identity, identities[1].id);
                assert!(
                    sqlx::query("PRAGMA foreign_key_check")
                        .fetch_all(&mut *tx)
                        .await
                        .unwrap()
                        .is_empty()
                );
            }
            tx.rollback().await.unwrap();
            drop(runtime);
        }
        c.close().await.unwrap();
    });
}
