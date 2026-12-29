//! Explicit host review references existing source identities; original data stays original.
use super::*;
use taviolo_runtime::{
    adapters::sources::opds::OpdsIdentity,
    persistence::{
        acquisitions::{
            DiscoveryEligibility, Opds2Collection, Opds2IdentityReviewInput,
            Opds2OriginalIdentityKind, Opds2ProjectedIdentityResolution,
        },
        catalogue::SourceItemIdentifier,
    },
};

#[test]
fn explicit_identity_reviews_reference_existing_source_provenance_without_changing_original_missing_fields_or_creating_partial_projection()
 {
    let mut body: serde_json::Value = serde_json::from_slice(BODY).unwrap();
    let mut first = body["publications"][0].clone();
    first["metadata"]
        .as_object_mut()
        .unwrap()
        .remove("identifier");
    first["links"][0]["href"] = serde_json::json!("../original-one.bin");
    let mut second = first.clone();
    second["metadata"]["identifier"] = serde_json::json!({"owned":"unsupported source shape"});
    second["links"][0]["href"] = serde_json::json!("../original-two.bin");
    body["publications"] = serde_json::json!([]);
    body["groups"] = serde_json::json!([{"metadata":{"title":"Owned reviewed collection"},"publications":[first,second]}]);
    let original = serde_json::to_vec(&body).unwrap();
    let bytes = original.clone();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            &bytes,
        ))
    });
    let origin = format!(
        "http://owned-identity-review.test:{}",
        network.address.port()
    );
    let (f, run, input) = prepare(
        &format!("{origin}/catalogs/original.json"),
        Opds2RunFailureDisposition::Fail,
    );
    let identities = block_on(async {
        let c = f.owner.client();
        let mut identities = Vec::new();
        for native in ["URN:Owned:Known:α", "urn:owned:known:two"] {
            identities.push(
                c.register_source_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.config.source,
                    &SourceItemIdentifier::parse(native).unwrap(),
                )
                .await
                .unwrap(),
            );
        }
        identities
    });
    let http = source(&origin, network.address);
    let observed = http.observe_opds2_run(&f.owner, input).unwrap();
    http.shutdown().unwrap();
    assert_eq!(network.requests().len(), 1);
    network.close();
    let collection = Opds2Collection::Group(NonZeroU16::MIN);
    let input = |index: usize| Opds2IdentityReviewInput {
        run: run.id,
        collection,
        publication: NonZeroU16::new(index as u16 + 1).unwrap(),
        identity: identities[index].identity.id,
    };
    let projected = block_on(async {
        let c = f.owner.client();
        assert!(
            c.project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                collection,
                vec![DiscoveryEligibility::Eligible; 2]
            )
            .await
            .is_err()
        );
        let first = c
            .review_recurring_opds2_identity(f.scope.principal, f.scope.library, true, input(0))
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(
            first.record.original_kind,
            Opds2OriginalIdentityKind::Missing
        );
        assert_eq!(first.record.identity, identities[0].identity);
        assert_eq!(first.record.catalog.reference, observed.catalog.reference);
        assert!(
            c.inspect_opds2_projection(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                collection,
                vec![DiscoveryEligibility::Eligible; 2]
            )
            .await
            .is_err()
        );
        assert!(
            c.inspect_opds2_projection(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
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
        let second = c
            .review_recurring_opds2_identity(f.scope.principal, f.scope.library, true, input(1))
            .await
            .unwrap();
        assert_eq!(
            second.record.original_kind,
            Opds2OriginalIdentityKind::Unsupported
        );
        let raw = c
            .resolve_opds2_catalog(
                f.scope.principal,
                f.scope.library,
                true,
                observed.catalog.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(raw.private_bytes(), original);
        assert_eq!(
            raw.catalog().groups()[0].publications()[0].identity(),
            &OpdsIdentity::Missing
        );
        assert_eq!(
            raw.catalog().groups()[0].publications()[1].identity(),
            &OpdsIdentity::Unsupported
        );
        let saved = c
            .project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                collection,
                vec![DiscoveryEligibility::Eligible; 2],
            )
            .await
            .unwrap();
        assert_eq!(saved.record.items.len(), 2);
        assert_eq!(saved.record.page.observations.len(), 2);
        for (index, item) in saved.record.items.iter().enumerate() {
            assert_eq!(
                saved.record.page.observations[index].item,
                identities[index].item.id
            );
            assert_eq!(
                saved.record.page.observations[index].identity,
                identities[index].identity.id
            );
            assert_eq!(
                saved.record.page.observations[index].identifier,
                identities[index].identity.identifier
            );
            assert!(matches!(
                item.identity_resolution,
                Opds2ProjectedIdentityResolution::Reviewed(_)
            ));
            let link = c
                .resolve_opds2_source_representation(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    item.representations[0],
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                link.source.unwrap().expose_secret(),
                format!(
                    "{origin}/original-{}.bin",
                    if index == 0 { "one" } else { "two" }
                )
            );
        }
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
        saved.record
    });
    let principal = f.scope.principal;
    let library = f.scope.library;
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_opds2_projection(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .unwrap(),
            projected
        );
        for index in 0..2 {
            assert!(
                c.review_recurring_opds2_identity(principal, library, true, input(index))
                    .await
                    .unwrap()
                    .replayed
            );
        }
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn reviewed_missing_root_identity_requires_explicit_collection_interface_and_never_relabels_original_bytes()
 {
    let mut body: serde_json::Value = serde_json::from_slice(BODY).unwrap();
    body["publications"][0]["metadata"]
        .as_object_mut()
        .unwrap()
        .remove("identifier");
    let original = serde_json::to_vec(&body).unwrap();
    let bytes = original.clone();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            &bytes,
        ))
    });
    let origin = format!("http://owned-reviewed-root.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/original.json"),
        Opds2RunFailureDisposition::Fail,
    );
    let known = block_on(f.owner.client().register_source_item(
        f.scope.principal,
        f.scope.library,
        true,
        f.config.source,
        &SourceItemIdentifier::parse("urn:owned:known-root").unwrap(),
    ))
    .unwrap();
    let http = source(&origin, network.address);
    let observed = http.observe_opds2_run(&f.owner, input).unwrap();
    http.shutdown().unwrap();
    assert_eq!(network.requests().len(), 1);
    network.close();
    block_on(async {
        let c = f.owner.client();
        c.review_recurring_opds2_identity(
            f.scope.principal,
            f.scope.library,
            true,
            Opds2IdentityReviewInput {
                run: run.id,
                collection: Opds2Collection::Root,
                publication: NonZeroU16::MIN,
                identity: known.identity.id,
            },
        )
        .await
        .unwrap();
        assert!(
            c.project_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .is_err()
        );
        assert!(
            c.inspect_opds2_projection(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        let saved = c
            .project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                Opds2Collection::Root,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert_eq!(saved.record.items.len(), 1);
        assert_eq!(saved.record.page.observations[0].item, known.item.id);
        assert_eq!(
            saved.record.page.observations[0].identity,
            known.identity.id
        );
        assert!(matches!(
            saved.record.items[0].identity_resolution,
            Opds2ProjectedIdentityResolution::Reviewed(_)
        ));
        let raw = c
            .resolve_opds2_catalog(
                f.scope.principal,
                f.scope.library,
                true,
                observed.catalog.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(raw.private_bytes(), original);
        assert_eq!(
            raw.catalog().publications()[0].identity(),
            &OpdsIdentity::Missing
        );
        assert!(
            c.project_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .is_err()
        );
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
        f.owner.shutdown().await.unwrap();
    });
}

fn missing_body() -> serde_json::Value {
    let mut body: serde_json::Value = serde_json::from_slice(BODY).unwrap();
    body["publications"][0]["metadata"]
        .as_object_mut()
        .unwrap()
        .remove("identifier");
    body
}
#[test]
fn reviewed_identity_requires_actual_original_source_provenance_and_an_original_unresolved_location_and_changed_decisions_conflict()
 {
    let (f, run, _) = super::collections::observed(missing_body());
    block_on(async {
        let c = f.owner.client();
        let other = c
            .register_discovery_source(
                f.scope.principal,
                f.scope.library,
                true,
                &DiscoverySourceNamespace::parse("opds2-runs-account").unwrap(),
                &DiscoverySourceIdentifier::parse("other-owned-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let identifier =
            SourceItemIdentifier::parse("urn:owned:known-but-only-other-source").unwrap();
        let known = c
            .register_source_item(f.scope.principal, f.scope.library, true, other, &identifier)
            .await
            .unwrap();
        let input = Opds2IdentityReviewInput {
            run: run.id,
            collection: Opds2Collection::Root,
            publication: NonZeroU16::MIN,
            identity: known.identity.id,
        };
        // A shared namespace is not provenance for the actual observed source.
        assert!(
            c.review_recurring_opds2_identity(f.scope.principal, f.scope.library, true, input)
                .await
                .is_err()
        );
        let actual = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &identifier,
            )
            .await
            .unwrap();
        assert_eq!(actual.identity, known.identity);
        for location in [
            Opds2IdentityReviewInput {
                collection: Opds2Collection::Group(NonZeroU16::MIN),
                ..input
            },
            Opds2IdentityReviewInput {
                publication: NonZeroU16::new(2).unwrap(),
                ..input
            },
        ] {
            assert!(
                c.review_recurring_opds2_identity(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    location
                )
                .await
                .is_err()
            );
        }
        assert!(
            c.review_recurring_opds2_identity(f.scope.principal, f.scope.library, false, input)
                .await
                .is_err()
        );
        let saved = c
            .review_recurring_opds2_identity(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap();
        assert!(!saved.replayed);
        let replacement = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:other-known-identity").unwrap(),
            )
            .await
            .unwrap();
        assert!(
            c.review_recurring_opds2_identity(
                f.scope.principal,
                f.scope.library,
                true,
                Opds2IdentityReviewInput {
                    identity: replacement.identity.id,
                    ..input
                }
            )
            .await
            .is_err()
        );
        assert_eq!(
            c.review_recurring_opds2_identity(f.scope.principal, f.scope.library, true, input)
                .await
                .unwrap()
                .record,
            saved.record
        );
        assert!(
            c.inspect_opds2_projection(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        f.owner.shutdown().await.unwrap();
    });
    let (f, run, _) = super::collections::observed(serde_json::from_slice(BODY).unwrap());
    block_on(async {
        let c = f.owner.client();
        let known = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:book1").unwrap(),
            )
            .await
            .unwrap();
        assert!(
            c.review_recurring_opds2_identity(
                f.scope.principal,
                f.scope.library,
                true,
                Opds2IdentityReviewInput {
                    run: run.id,
                    collection: Opds2Collection::Root,
                    publication: NonZeroU16::MIN,
                    identity: known.identity.id
                }
            )
            .await
            .is_err()
        );
        let saved = c
            .project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                Opds2Collection::Root,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert_eq!(
            saved.record.items[0].identity_resolution,
            Opds2ProjectedIdentityResolution::Original
        );
        f.owner.shutdown().await.unwrap();
    });
}
#[test]
fn exact_review_metadata_replays_without_the_private_key_but_original_link_resolution_still_requires_it()
 {
    let (f, run, _) = super::collections::observed(missing_body());
    let input = block_on(async {
        let c = f.owner.client();
        let identity = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:keyless-review").unwrap(),
            )
            .await
            .unwrap()
            .identity
            .id;
        let input = Opds2IdentityReviewInput {
            run: run.id,
            collection: Opds2Collection::Root,
            publication: NonZeroU16::MIN,
            identity,
        };
        c.review_recurring_opds2_identity(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap();
        input
    });
    let projected = block_on(f.owner.client().project_recurring_opds2_collection(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        Opds2Collection::Root,
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap()
    .record;
    let principal = f.scope.principal;
    let library = f.scope.library;
    block_on(f.owner.shutdown()).unwrap();
    let key = f.root.path().join("acquisition.key");
    let original_key = std::fs::read(&key).unwrap();
    let held_key = key.with_file_name("owned-review-key-backup");
    std::fs::rename(&key, &held_key).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert!(
            c.review_recurring_opds2_identity(principal, library, true, input)
                .await
                .unwrap()
                .replayed
        );
        assert_eq!(
            c.inspect_opds2_projection(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .unwrap(),
            projected
        );
        assert!(
            c.resolve_opds2_source_representation(
                principal,
                library,
                true,
                projected.items[0].representations[0]
            )
            .await
            .is_err()
        );
        assert!(!key.exists());
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(&held_key, &key).unwrap();
    assert_eq!(std::fs::read(&key).unwrap(), original_key);
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert!(
            owner
                .client()
                .resolve_opds2_source_representation(
                    principal,
                    library,
                    true,
                    projected.items[0].representations[0]
                )
                .await
                .unwrap()
                .unwrap()
                .source
                .is_some()
        );
        owner.shutdown().await.unwrap();
    });
}

fn review_counts(root: &std::path::Path) -> [i64; 4] {
    use sqlx::{ConnectOptions, Connection};
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let counts:(i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds2_identity_reviews),(SELECT count(*) FROM discovery_opds2_collection_maps),(SELECT count(*) FROM recurring_opds2_pages),(SELECT count(*) FROM acquisition_jobs)").fetch_one(&mut c).await.unwrap();
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        [counts.0, counts.1, counts.2, counts.3]
    })
}
#[test]
fn review_native_refusal_ignored_write_and_deferred_commit_failure_leave_original_observation_without_any_partial_review_map_or_job()
 {
    let mut faults = Vec::new();
    for table in [
        "discovery_opds2_collection_maps",
        "discovery_opds2_collection_members",
        "discovery_opds2_collection_map_completions",
        "recurring_opds2_identity_reviews",
    ] {
        for action in ["IGNORE", "ABORT,'owned review fixture rejection'"] {
            faults.push(format!("CREATE TRIGGER owned_review_reject BEFORE INSERT ON {table} BEGIN SELECT RAISE({action}); END;"));
        }
    }
    faults.push("CREATE TABLE owned_review_commit_failure(id INTEGER REFERENCES authority_principals(id) DEFERRABLE INITIALLY DEFERRED) STRICT;CREATE TRIGGER owned_review_reject AFTER INSERT ON recurring_opds2_identity_reviews BEGIN INSERT INTO owned_review_commit_failure VALUES(9223372036854775807); END;".into());
    let (f, run, observed) = super::collections::observed(missing_body());
    let principal = f.scope.principal;
    let library = f.scope.library;
    let identity = block_on(f.owner.client().register_source_item(
        principal,
        library,
        true,
        f.config.source,
        &SourceItemIdentifier::parse("urn:owned:fault-review").unwrap(),
    ))
    .unwrap()
    .identity
    .id;
    let input = Opds2IdentityReviewInput {
        run: run.id,
        collection: Opds2Collection::Root,
        publication: NonZeroU16::MIN,
        identity,
    };
    let key = std::fs::read(f.root.path().join("acquisition.key")).unwrap();
    block_on(f.owner.shutdown()).unwrap();
    // All cases start from the same authentic closed observation, with a fresh
    // root and native owner per case. Provisioning and HTTP completion run once.
    let baseline =
        taviolo_runtime::persistence::StateAuthority::try_acquire(f.root.path()).unwrap();
    for fault in faults {
        let root = tempfile::tempdir().unwrap();
        copy_owned_review_fixture(baseline.root(), root.path());
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        assert_eq!(review_counts(root.path()), [0; 4]);
        super::transactions::sql(root.path(), &fault);
        assert!(
            block_on(
                owner
                    .client()
                    .review_recurring_opds2_identity(principal, library, true, input)
            )
            .is_err()
        );
        assert_eq!(review_counts(root.path()), [0; 4]);
        assert_eq!(
            block_on(
                owner
                    .client()
                    .inspect_recurring_opds2_run_observation(principal, library, true, run.id)
            )
            .unwrap()
            .unwrap(),
            observed
        );
        assert_eq!(
            std::fs::read(root.path().join("acquisition.key")).unwrap(),
            key
        );
        super::transactions::sql(root.path(), "DROP TRIGGER owned_review_reject;");
        assert!(
            !block_on(
                owner
                    .client()
                    .review_recurring_opds2_identity(principal, library, true, input)
            )
            .unwrap()
            .replayed
        );
        assert_eq!(review_counts(root.path()), [1, 1, 0, 0]);
        block_on(owner.shutdown()).unwrap();
    }
    assert_eq!(
        std::fs::read(baseline.root().join("acquisition.key")).unwrap(),
        key
    );
    assert_eq!(review_counts(baseline.root()), [0; 4]);
}
#[test]
fn completed_review_decision_is_immutable_retained_and_cannot_be_added_to_an_already_projected_run()
{
    use sqlx::{ConnectOptions, Connection};
    let mut body = missing_body();
    body["groups"] = serde_json::json!([{"metadata":{"title":"Unselected original"},"publications":body["publications"].clone()}]);
    let (f, run, _) = super::collections::observed(body);
    block_on(async {
        let c = f.owner.client();
        let identity = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:retained-review").unwrap(),
            )
            .await
            .unwrap()
            .identity
            .id;
        c.review_recurring_opds2_identity(
            f.scope.principal,
            f.scope.library,
            true,
            Opds2IdentityReviewInput {
                run: run.id,
                collection: Opds2Collection::Root,
                publication: NonZeroU16::MIN,
                identity,
            },
        )
        .await
        .unwrap();
        c.project_recurring_opds2_collection(
            f.scope.principal,
            f.scope.library,
            true,
            run.id,
            Opds2Collection::Root,
            vec![DiscoveryEligibility::Eligible],
        )
        .await
        .unwrap();
        assert!(
            c.review_recurring_opds2_identity(
                f.scope.principal,
                f.scope.library,
                true,
                Opds2IdentityReviewInput {
                    run: run.id,
                    collection: Opds2Collection::Group(NonZeroU16::MIN),
                    publication: NonZeroU16::MIN,
                    identity
                }
            )
            .await
            .is_err()
        );
        f.owner.shutdown().await.unwrap();
    });
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(f.root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for statement in [
            "UPDATE recurring_opds2_identity_reviews SET identity_id=identity_id",
            "DELETE FROM recurring_opds2_identity_reviews",
            "INSERT OR REPLACE INTO recurring_opds2_identity_reviews SELECT * FROM recurring_opds2_identity_reviews",
            "INSERT INTO recurring_opds2_identity_reviews SELECT run_id,source_id,revision,1,publication,original_kind,identity_id,recorded_at FROM recurring_opds2_identity_reviews",
        ] {
            assert!(sqlx::query(statement).execute(&mut c).await.is_err());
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
}

fn copy_owned_review_fixture(from: &std::path::Path, to: &std::path::Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        // Each copied root receives its own coordination lock from its new owner.
        if entry.file_name() == "instance.lock" {
            continue;
        }
        let kind = entry.file_type().unwrap();
        let target = to.join(entry.file_name());
        assert!(!kind.is_symlink());
        if kind.is_dir() {
            std::fs::create_dir(&target).unwrap();
            copy_owned_review_fixture(&entry.path(), &target);
            std::fs::set_permissions(&target, entry.metadata().unwrap().permissions()).unwrap();
        } else {
            assert!(kind.is_file());
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
