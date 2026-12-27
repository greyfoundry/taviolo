use super::*;
use crate::persistence::{
    local_authority::{ProvisioningKey, provision_local_scope},
    store::StoreOwner,
};
use std::{num::NonZeroU16, path::Path};

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn setup(root: &Path) -> (StoreOwner, SessionService) {
    let scope = provision_local_scope(
        root,
        &ProvisioningKey::parse("library-session-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(8).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    block_on(credentials.set_password(
        scope.principal,
        &LoginName::parse("user").unwrap(),
        0,
        Password::new(b"synthetic passphrase".to_vec()).unwrap(),
    ))
    .unwrap();
    (
        owner,
        SessionService::new(credentials, Duration::from_secs(3600)).unwrap(),
    )
}
async fn token(service: &SessionService) -> SessionToken {
    service
        .login(
            &LoginName::parse("user").unwrap(),
            Password::new(b"synthetic passphrase".to_vec()).unwrap(),
        )
        .await
        .unwrap()
        .unwrap()
}

#[test]
fn normal_session_diagnostics_remain_redacted_across_logout() {
    let root = tempfile::tempdir().unwrap();
    let (owner, service) = setup(root.path());
    block_on(async {
        let token = token(&service).await;
        let current = service.resume(&token).await.unwrap().unwrap();
        assert!(service.is_current(&current).await.unwrap());
        for diagnostic in [
            format!("{token:?}"),
            format!("{current:?}"),
            format!("{:?}", service.adapter),
        ] {
            assert!(
                !diagnostic.contains(token.expose_secret()),
                "session diagnostics must exclude the issued credential"
            );
        }

        service.logout(&token).await.unwrap();
        assert!(!service.is_current(&current).await.unwrap());
        assert!(service.resume(&token).await.unwrap().is_none());
        for diagnostic in [format!("{token:?}"), format!("{current:?}")] {
            assert!(
                !diagnostic.contains(token.expose_secret()),
                "retained observations must keep diagnostics redacted"
            );
        }
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn actual_independent_library_requests_cannot_save_after_flush_or_recreate_missing_auth() {
    let root = tempfile::tempdir().unwrap();
    let (owner, service) = setup(root.path());
    block_on(async {
        let token = token(&service).await;
        let one = service.resume(&token).await.unwrap().unwrap();
        let two = service.resume(&token).await.unwrap().unwrap();
        two.session.flush().await.unwrap();
        assert_eq!(
            library_error(one.session.save().await.unwrap_err()),
            SessionError::Inactive
        );
        assert!(service.resume(&token).await.unwrap().is_none());
        let missing = Session::new(
            Some(token.id().unwrap()),
            Arc::clone(&service.adapter),
            None,
        );
        assert!(missing.get::<Binding>(AUTH_KEY).await.unwrap().is_none());
        assert_eq!(
            library_error(missing.save().await.unwrap_err()),
            SessionError::Integrity
        );
        assert!(service.resume(&token).await.unwrap().is_none());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn adapter_retries_real_collision_rejects_arbitrary_data_and_preserves_expiry_binding() {
    let root = tempfile::tempdir().unwrap();
    let (owner, service) = setup(root.path());
    block_on(async {
        let token = token(&service).await;
        let mut record = service
            .adapter
            .load(&token.id().unwrap())
            .await
            .unwrap()
            .unwrap();
        let original = record.clone();
        service.adapter.create(&mut record).await.unwrap();
        assert_ne!(record.id, original.id);
        assert_eq!(record.data, original.data);
        assert_eq!(
            service.adapter.load(&original.id).await.unwrap().unwrap(),
            original
        );
        record.id = Id::default();
        record
            .data
            .insert("arbitrary".into(), serde_json::json!({"principal":1}));
        assert!(service.adapter.create(&mut record).await.is_err());
        record = original.clone();
        let mut binding = SessionRow::from_record(&record).unwrap().binding;
        binding.expires_at += 1;
        record.expiry_date = date(binding.expires_at).unwrap();
        record
            .data
            .insert(AUTH_KEY.into(), serde_json::to_value(binding).unwrap());
        assert!(service.adapter.save(&record).await.is_err());
        assert_eq!(
            service.adapter.load(&original.id).await.unwrap().unwrap(),
            original
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn upstream_backend_encoding_and_decoding_values_never_escape_fixed_diagnostics() {
    for error in [
        session_store::Error::Backend("synthetic bearer sentinel".into()),
        session_store::Error::Encode("synthetic bearer sentinel".into()),
        session_store::Error::Decode("synthetic bearer sentinel".into()),
    ] {
        let mapped = library_error(session::Error::Store(error));
        assert_eq!(mapped, SessionError::Integrity);
        assert!(!format!("{mapped:?} {mapped}").contains("sentinel"));
    }
    for error in STORE_ERRORS {
        assert_eq!(library_error(session::Error::Store(backend(error))), error);
    }
}
