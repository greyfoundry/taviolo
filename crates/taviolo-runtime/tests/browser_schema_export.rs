use taviolo_runtime::execution::native::browser_service_json_v1;

#[test]
fn native_session_schema_export_matches_reviewed_bytes_without_state_configuration() {
    let expected = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/openapi/v1-browser-session.json"
    ))
    .unwrap()
    .replace("\r\n", "\n");
    assert_eq!(browser_service_json_v1(false).unwrap(), expected);
    assert_eq!(browser_service_json_v1(false).unwrap(), expected);
}

#[test]
fn native_queue_schema_export_keeps_the_explicit_composition_and_reviewed_bytes() {
    let expected = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/openapi/v1-browser-http-queue.json"
    ))
    .unwrap()
    .replace("\r\n", "\n");
    assert_eq!(browser_service_json_v1(true).unwrap(), expected);
    assert_ne!(
        browser_service_json_v1(true).unwrap(),
        browser_service_json_v1(false).unwrap()
    );
}

#[test]
fn native_admission_schema_export_matches_only_the_explicit_owned_contract() {
    let expected = serde_json::to_string_pretty(&taviolo_api::browser_admission_service_schema())
        .unwrap()
        + "\n";
    assert_eq!(
        taviolo_runtime::execution::native::browser_admission_service_json_v1().unwrap(),
        expected
    );
    assert_ne!(expected, browser_service_json_v1(true).unwrap());
}
