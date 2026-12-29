use super::*;
use taviolo_runtime::persistence::acquisitions::DiscoveryEligibility;

#[test]
fn actual_opds2_consumer_checks_all_six_fresh_ceilings_before_io_and_retains_original_configuration_after_an_edit()
 {
    let network = HttpFixture::new(|request| {
        assert!(request.starts_with(b"GET /original "));
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            BODY,
        ))
    });
    let origin = format!("http://owned-opds2-bounds.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/original"),
        Opds2RunFailureDisposition::Fail,
    );
    block_on(f.owner.client().revise_opds2_source_configuration(
        f.scope.principal,
        f.scope.library,
        true,
        run.configuration.reference.source,
        2,
        configuration("future-must-not-retarget"),
    ))
    .unwrap();
    let http = source(&origin, network.address);
    for (bytes, entries, depth, text, links, nodes) in [
        (65535, 64, 16, 4096, 4, 4096),
        (65536, 63, 16, 4096, 4, 4096),
        (65536, 64, 15, 4096, 4, 4096),
        (65536, 64, 16, 4095, 4, 4096),
        (65536, 64, 16, 4096, 3, 4096),
        (65536, 64, 16, 4096, 4, 4095),
    ] {
        assert!(
            http.observe_opds2_run(
                &f.owner,
                Opds2RunExecutionInput {
                    limits: Opds2RunClaimLimits {
                        opds: OpdsLimits::new(bytes, entries, depth, text, links, nodes).unwrap(),
                        ..limits()
                    },
                    ..input
                }
            )
            .is_err()
        );
        assert!(network.requests().is_empty());
        assert_eq!(
            block_on(f.owner.client().inspect_recurring_opds2_run_lease(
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
    }
    let observed = http.observe_opds2_run(&f.owner, input).unwrap();
    assert_eq!(
        observed.run.configuration.reference,
        run.configuration.reference
    );
    assert!(!observed.run.configuration.current);
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn malformed_truncated_empty_and_oversized_owned_documents_retire_after_stop_without_partial_catalogs_or_pages()
 {
    for wire in [
        response(200, "", b"{"),
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            BODY.len() + 100
        )
        .into_bytes()
        .into_iter()
        .chain(BODY.iter().copied())
        .collect(),
        response(200, "", b""),
        response(200, "", &vec![b' '; 65537]),
    ] {
        let network = HttpFixture::new(move |_| Reply::Raw(wire.clone()));
        let origin = format!("http://owned-opds2-invalid.test:{}", network.address.port());
        let (f, run, input) = prepare(
            &format!("{origin}/catalog"),
            Opds2RunFailureDisposition::Fail,
        );
        let http = source(&origin, network.address);
        let result = http.observe_opds2_run(&f.owner, input).unwrap_err();
        assert_eq!(result.record.unwrap().state, JobState::Failed);
        assert_eq!(network.requests().len(), 1);
        block_on(async {
            let c = f.owner.client();
            assert!(
                c.inspect_opds2_catalog_head(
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
                c.inspect_recurring_opds2_run_observation(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .is_none()
            );
            assert!(
                c.inspect_recurring_discovery_page_head(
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
                c.inspect_recurring_opds2_run_lease(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .is_none()
            );
        });
        http.shutdown().unwrap();
        network.close();
        block_on(f.owner.shutdown()).unwrap();
    }
}

#[test]
fn complete_grouped_owned_catalog_retains_all_custody_and_requires_resolution_without_a_partial_root_page()
 {
    let mut catalog: serde_json::Value = serde_json::from_slice(BODY).unwrap();
    catalog["groups"] = serde_json::json!([{"metadata":{"title":"Owned unresolved collection"},"publications":[catalog["publications"][0].clone()]}]);
    let bytes = serde_json::to_vec(&catalog).unwrap();
    let expected = bytes.clone();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            &bytes,
        ))
    });
    let origin = format!("http://owned-opds2-groups.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds2RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let observed = http.observe_opds2_run(&f.owner, input).unwrap();
    assert_eq!(observed.http.byte_length, expected.len() as u64);
    block_on(async {
        let c = f.owner.client();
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
        assert_eq!(raw.private_bytes(), expected);
        assert_eq!(raw.catalog().groups().len(), 1);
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
            c.inspect_recurring_discovery_page_head(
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
    });
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
