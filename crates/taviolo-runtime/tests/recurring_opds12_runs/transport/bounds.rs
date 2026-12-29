use super::*;

#[test]
fn actual_opds12_consumer_checks_all_eight_fresh_ceilings_before_io_and_retains_original_configuration_after_an_edit()
 {
    let network = HttpFixture::new(|request| {
        assert!(request.starts_with(b"GET /original "));
        Reply::Raw(response(
            200,
            "Content-Type: application/atom+xml\r\n",
            BODY,
        ))
    });
    let origin = format!("http://owned-opds12-bounds.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/original"),
        Opds12RunFailureDisposition::Fail,
    );
    block_on(f.owner.client().revise_opds12_source_configuration(
        f.scope.principal,
        f.scope.library,
        true,
        run.configuration.reference.source,
        2,
        configuration("future-must-not-retarget"),
    ))
    .unwrap();
    let http = source(&origin, network.address);
    for (bytes, entries, depth, text, links, events, attributes, namespaces) in [
        (65535, 64, 16, 4096, 4, 4096, 32, 128),
        (65536, 63, 16, 4096, 4, 4096, 32, 128),
        (65536, 64, 15, 4096, 4, 4096, 32, 128),
        (65536, 64, 16, 4095, 4, 4096, 32, 128),
        (65536, 64, 16, 4096, 3, 4096, 32, 128),
        (65536, 64, 16, 4096, 4, 4095, 32, 128),
        (65536, 64, 16, 4096, 4, 4096, 31, 128),
        (65536, 64, 16, 4096, 4, 4096, 32, 127),
    ] {
        assert!(
            http.observe_opds12_run(
                &f.owner,
                Opds12RunExecutionInput {
                    limits: Opds12RunClaimLimits {
                        opds: Opds12Limits::new(Opds12Bounds {
                            bytes,
                            entries,
                            depth,
                            text,
                            links,
                            events,
                            attributes,
                            namespaces
                        })
                        .unwrap(),
                        ..limits()
                    },
                    ..input
                }
            )
            .is_err()
        );
        assert!(network.requests().is_empty());
        assert_eq!(
            block_on(f.owner.client().inspect_recurring_opds12_run_lease(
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
    let observed = http.observe_opds12_run(&f.owner, input).unwrap();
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
        response(200, "", b"<feed>"),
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
        let origin = format!(
            "http://owned-opds12-invalid.test:{}",
            network.address.port()
        );
        let (f, run, input) = prepare(
            &format!("{origin}/catalog"),
            Opds12RunFailureDisposition::Fail,
        );
        let http = source(&origin, network.address);
        let result = http.observe_opds12_run(&f.owner, input).unwrap_err();
        assert_eq!(result.record.unwrap().state, JobState::Failed);
        assert_eq!(network.requests().len(), 1);
        block_on(async {
            let c = f.owner.client();
            assert!(
                c.inspect_opds12_document_head(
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
                c.inspect_recurring_opds12_run_observation(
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
                c.inspect_recurring_opds12_run_lease(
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
