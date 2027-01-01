//! Normal session-scoped admission over disposable in-process native state.
use std::{
    num::{NonZeroU8, NonZeroU16, NonZeroU32},
    time::Duration,
};
use taviolo_core::{jobs::JobState, security::Action};
use taviolo_runtime::{
    credentials::{CredentialService, LoginName, Password, sessions::SessionService},
    persistence::{
        acquisitions::{AcquisitionError, AcquisitionKey, HttpAcquisitionRequest, SourceUri},
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::{RequestError, StoreOwner},
    },
};

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(future)
}
fn request() -> HttpAcquisitionRequest {
    HttpAcquisitionRequest::new(
        SourceUri::from_owned("https://fixture.invalid/owned-admission".into()).unwrap(),
        128,
        3,
    )
    .unwrap()
}
fn password() -> Password {
    Password::new(b"owned admission passphrase".to_vec()).unwrap()
}
struct Fixture {
    directory: tempfile::TempDir,
    scope: ProvisionedScope,
    owner: StoreOwner,
    credentials: CredentialService,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            directory.path(),
            &ProvisioningKey::parse("session-admission").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(directory.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let credentials = CredentialService::new(owner.client(), NonZeroU16::MIN).unwrap();
        block_on(async {
            credentials
                .set_password(
                    scope.principal,
                    &LoginName::parse("controller").unwrap(),
                    0,
                    password(),
                )
                .await
                .unwrap();
            owner
                .client()
                .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
        });
        Self {
            directory,
            scope,
            owner,
            credentials,
        }
    }
    fn sessions(&self, lifetime: u64) -> SessionService {
        SessionService::new(self.credentials.clone(), Duration::from_secs(lifetime)).unwrap()
    }
}

#[test]
fn admission_replays_at_capacity_and_after_cold_session_restore() {
    let fixture = Fixture::new();
    let sessions = fixture.sessions(3600);
    let key = AcquisitionKey::parse("owned-admission-retry").unwrap();
    let (token, original) = block_on(async {
        let token = sessions
            .login(&LoginName::parse("controller").unwrap(), password())
            .await
            .unwrap()
            .unwrap();
        let current = sessions.resume(&token).await.unwrap().unwrap();
        let admitted = sessions
            .admit_http_job(
                &current,
                fixture.scope.library,
                true,
                &key,
                request(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap();
        assert!(!admitted.replayed);
        assert_eq!(admitted.record.principal, fixture.scope.principal);
        assert_eq!(admitted.record.library, fixture.scope.library);
        assert_eq!(admitted.record.max_bytes, 128);
        assert_eq!(admitted.record.snapshot.max_attempts.get(), 3);
        assert!(matches!(
            admitted.record.snapshot.state,
            JobState::Ready { .. }
        ));
        let replay = sessions
            .admit_http_job(
                &current,
                fixture.scope.library,
                true,
                &key,
                request(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, admitted.record);
        let capacity = sessions
            .admit_http_job(
                &current,
                fixture.scope.library,
                true,
                &AcquisitionKey::parse("another-owned-admission").unwrap(),
                request(),
                NonZeroU32::MIN,
            )
            .await;
        assert!(matches!(
            capacity,
            Err(RequestError::Operation(AcquisitionError::Capacity))
        ));
        (token, admitted.record)
    });
    drop(sessions);
    drop(fixture.credentials);
    block_on(fixture.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(fixture.directory.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::MIN).unwrap();
    let sessions = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
    block_on(async {
        let current = sessions.resume(&token).await.unwrap().unwrap();
        let replay = sessions
            .admit_http_job(
                &current,
                fixture.scope.library,
                true,
                &key,
                request(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, original);
        let page = owner
            .client()
            .list_http_acquisitions(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                None,
                NonZeroU8::new(8).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page.entries.len(), 1);
        assert!(page.next_after.is_none());
    });
    drop(sessions);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn admission_observes_completed_normal_lifecycle_and_current_scope() {
    for lifecycle in [
        "current",
        "logout",
        "password_revision",
        "grant_revocation",
        "operator_denial",
        "foreign_service",
        "expiry",
    ] {
        let fixture = Fixture::new();
        let sessions = fixture.sessions(if lifecycle == "expiry" { 5 } else { 3600 });
        block_on(async {
            let name = LoginName::parse("controller").unwrap();
            let token = sessions.login(&name, password()).await.unwrap().unwrap();
            let current = sessions.resume(&token).await.unwrap().unwrap_or_else(|| {
                panic!("new {lifecycle} fixture must restore before lifecycle step")
            });
            let other = fixture.sessions(3600);
            match lifecycle {
                "logout" => sessions.logout(&token).await.unwrap(),
                "password_revision" => {
                    fixture
                        .credentials
                        .set_password(
                            fixture.scope.principal,
                            &name,
                            1,
                            Password::new(b"owned replacement passphrase".to_vec()).unwrap(),
                        )
                        .await
                        .unwrap();
                }
                "grant_revocation" => {
                    fixture
                        .owner
                        .client()
                        .revoke_local_grant(
                            fixture.scope.principal,
                            fixture.scope.library,
                            Action::CreateJob,
                        )
                        .await
                        .unwrap();
                }
                "expiry" => {
                    tokio::time::sleep(Duration::from_secs(6)).await;
                    assert!(
                        time::OffsetDateTime::now_utc().unix_timestamp()
                            >= current.expires_at_unix_seconds()
                    );
                }
                _ => {}
            }
            let service = if lifecycle == "foreign_service" {
                &other
            } else {
                &sessions
            };
            let admitted = service
                .admit_http_job(
                    &current,
                    fixture.scope.library,
                    lifecycle != "operator_denial",
                    &AcquisitionKey::parse("normal-lifecycle-admission").unwrap(),
                    request(),
                    NonZeroU32::MIN,
                )
                .await;
            if lifecycle == "current" {
                assert!(!admitted.unwrap().replayed);
            } else {
                assert!(
                    matches!(
                        admitted,
                        Err(RequestError::Operation(AcquisitionError::Denied))
                    ),
                    "{lifecycle}"
                );
                if lifecycle == "grant_revocation" {
                    fixture
                        .owner
                        .client()
                        .grant_local_action(
                            fixture.scope.principal,
                            fixture.scope.library,
                            Action::CreateJob,
                        )
                        .await
                        .unwrap();
                }
                let page = fixture
                    .owner
                    .client()
                    .list_http_acquisitions(
                        fixture.scope.principal,
                        fixture.scope.library,
                        true,
                        None,
                        NonZeroU8::MIN,
                    )
                    .await
                    .unwrap();
                assert!(page.entries.is_empty(), "{lifecycle}");
            }
        });
        drop(sessions);
        drop(fixture.credentials);
        block_on(fixture.owner.shutdown()).unwrap();
    }
}

#[test]
fn admission_reports_unavailable_after_acknowledged_owner_closure() {
    let fixture = Fixture::new();
    let sessions = fixture.sessions(3600);
    let current = block_on(async {
        let token = sessions
            .login(&LoginName::parse("controller").unwrap(), password())
            .await
            .unwrap()
            .unwrap();
        sessions.resume(&token).await.unwrap().unwrap()
    });
    block_on(fixture.owner.shutdown()).unwrap();
    let result = block_on(sessions.admit_http_job(
        &current,
        fixture.scope.library,
        true,
        &AcquisitionKey::parse("closed-owner-admission").unwrap(),
        request(),
        NonZeroU32::MIN,
    ));
    assert!(matches!(result, Err(RequestError::Unavailable)));
}
