use taviolo_api::v1::session::{SessionLogin, SessionStatus};

#[test]
fn login_request_strictly_bounds_and_redacts_owned_input() {
    let login: SessionLogin =
        serde_json::from_str(r#"{"login_name":"user","password":"synthetic passphrase"}"#).unwrap();
    assert!(!format!("{login:?}").contains("user"));
    assert!(!format!("{login:?}").contains("passphrase"));
    let (name, password) = login.into_parts();
    assert_eq!(name, "user");
    assert_eq!(password.into_secret_bytes(), b"synthetic passphrase");
    for value in [
        r#"{"login_name":"user","password":"x","extra":true}"#,
        r#"{"login_name":"user","password":"x","password":"y"}"#,
        r#"{"login_name":"","password":"x"}"#,
        r#"{"login_name":"user","password":""}"#,
    ] {
        assert!(serde_json::from_str::<SessionLogin>(value).is_err());
    }
}

#[test]
fn session_response_tolerates_additions_without_bearer_fields() {
    let value: SessionStatus =
        serde_json::from_str(r#"{"authenticated":true,"expires_at":2000000000,"future":true}"#)
            .unwrap();
    assert!(value.authenticated);
    assert_eq!(
        serde_json::to_value(value).unwrap(),
        serde_json::json!({"authenticated":true,"expires_at":2000000000i64})
    );
}

#[test]
fn decoded_utf8_byte_limits_and_schema_password_metadata_are_explicit() {
    for size in [1, 1024] {
        let value = serde_json::json!({"login_name":"x".repeat(64),"password":"x".repeat(size)});
        let input: SessionLogin = serde_json::from_value(value).unwrap();
        assert_eq!(input.into_parts().1.into_secret_bytes().len(), size);
    }
    for (name, password) in [
        ("x".repeat(65), "x".into()),
        ("x".into(), "x".repeat(1025)),
        ("x".into(), "😀".repeat(257)),
    ] {
        assert!(
            serde_json::from_value::<SessionLogin>(
                serde_json::json!({"login_name":name,"password":password})
            )
            .is_err()
        );
    }
    let value = serde_json::to_value(taviolo_api::components_schema()).unwrap();
    let password = &value["components"]["schemas"]["SessionLogin"]["properties"]["password"];
    assert_eq!(password["type"], "string");
    assert_eq!(password["format"], "password");
    assert_eq!(password["writeOnly"], true);
    assert_eq!(password["maxLength"], 1024);
}
