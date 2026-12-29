use super::*;
use taviolo_runtime::persistence::acquisitions::{
    AcquisitionError, DiscoveryEligibility, Opds2Collection,
};
use taviolo_runtime::persistence::store::RequestError;

#[test]
fn explicit_original_group_selection_keeps_complete_custody_and_resolves_only_its_original_links_after_cold_reopen()
 {
    let mut body: serde_json::Value = serde_json::from_slice(BODY).unwrap();
    let mut first = body["publications"][0].clone();
    first["metadata"]["identifier"] = serde_json::json!("URN:Owned:CaseSensitive:α");
    first["links"][0]["href"] = serde_json::json!("../chosen/first.bin");
    let mut second = first.clone();
    second["metadata"]["identifier"] = serde_json::json!("urn:owned:second");
    second["links"][0]["href"] = serde_json::json!("../chosen/second.bin");
    body["groups"] = serde_json::json!([
        {"metadata":{"title":"unselected unresolved collection"},"publications":[{"metadata":{"title":"no identifier"},"links":[]}]},
        {"metadata":{"title":"explicitly selected collection"},"publications":[first,second]}
    ]);
    let bytes = serde_json::to_vec(&body).unwrap();
    let retained = bytes.clone();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            &bytes,
        ))
    });
    let origin = format!("http://owned-collection.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalogs/original.json"),
        Opds2RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let observed = http.observe_opds2_run(&f.owner, input).unwrap();
    http.shutdown().unwrap();
    assert_eq!(network.requests().len(), 1);
    network.close();
    let selected = Opds2Collection::Group(NonZeroU16::new(2).unwrap());
    let record = block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.project_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2ResolutionRequired)
        );
        let saved = c
            .project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                selected,
                vec![DiscoveryEligibility::Eligible; 2],
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.record.collection, selected);
        assert_eq!(saved.record.catalog, observed.catalog);
        assert_eq!(saved.record.items.len(), 2);
        assert_eq!(
            saved.record.page.observations[0]
                .identifier
                .expose_identifier(),
            "URN:Owned:CaseSensitive:α"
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
        assert_eq!(raw.private_bytes(), retained);
        assert_eq!(raw.catalog().groups().len(), 2);
        assert_eq!(raw.catalog().publications().len(), 1);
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
        assert!(
            c.project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                Opds2Collection::Root,
                vec![DiscoveryEligibility::Eligible; 2]
            )
            .await
            .is_err()
        );
        assert!(
            c.project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                selected,
                vec![DiscoveryEligibility::Ineligible; 2]
            )
            .await
            .is_err()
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
            record
        );
        assert!(
            c.project_recurring_opds2_collection(
                principal,
                library,
                true,
                run.id,
                selected,
                vec![DiscoveryEligibility::Eligible; 2]
            )
            .await
            .unwrap()
            .replayed
        );
        for (i, item) in record.items.iter().enumerate() {
            let link = c
                .resolve_opds2_source_representation(
                    principal,
                    library,
                    true,
                    item.representations[0],
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                link.source.unwrap().expose_secret(),
                format!(
                    "{origin}/chosen/{}.bin",
                    if i == 0 { "first" } else { "second" }
                )
            );
        }
        owner.shutdown().await.unwrap();
    });
}

pub(super) fn observed(
    body: serde_json::Value,
) -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringOpds2RunRecord,
    taviolo_runtime::persistence::acquisitions::Opds2RunObserved,
) {
    let bytes = serde_json::to_vec(&body).unwrap();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            &bytes,
        ))
    });
    let origin = format!(
        "http://owned-collection-fixture.test:{}",
        network.address.port()
    );
    let (f, run, input) = prepare(
        &format!("{origin}/catalog.json"),
        Opds2RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let observed = http.observe_opds2_run(&f.owner, input).unwrap();
    http.shutdown().unwrap();
    assert_eq!(network.requests().len(), 1);
    network.close();
    (f, run, observed)
}
fn body() -> serde_json::Value {
    serde_json::from_slice(BODY).unwrap()
}
fn group(ordinal: u16) -> Opds2Collection {
    Opds2Collection::Group(NonZeroU16::new(ordinal).unwrap())
}
fn assert_no_projection(
    f: &Fixture,
    cycle: taviolo_runtime::persistence::acquisitions::DiscoveryCycleId,
) {
    block_on(async {
        let c = f.owner.client();
        assert!(
            c.inspect_opds2_projection(f.scope.principal, f.scope.library, true, cycle)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                f.scope.principal,
                f.scope.library,
                true,
                cycle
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
    });
    assert_eq!(native_counts(f.root.path()), [0; 9]);
}
fn native_counts(root: &std::path::Path) -> [i64; 9] {
    use sqlx::{ConnectOptions, Connection};
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let counts:(i64,i64,i64,i64,i64,i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM discovery_opds2_collection_maps),(SELECT count(*) FROM discovery_opds2_collection_members),(SELECT count(*) FROM discovery_opds2_collection_map_completions),(SELECT count(*) FROM recurring_opds2_collection_selections),(SELECT count(*) FROM recurring_opds2_modes),(SELECT count(*) FROM recurring_opds2_pages),(SELECT count(*) FROM recurring_opds2_items),(SELECT count(*) FROM recurring_observations),(SELECT count(*) FROM recurring_item_charges)").fetch_one(&mut c).await.unwrap();
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        [
            counts.0, counts.1, counts.2, counts.3, counts.4, counts.5, counts.6, counts.7,
            counts.8,
        ]
    })
}

#[path = "collections/contracts.rs"]
mod contracts;

#[path = "collections/transactions.rs"]
mod transactions;
