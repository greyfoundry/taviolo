//! Normal ordered lifecycle guarantees for the new transactional cancellation.
use super::*;
use crate::persistence::{
    acquisitions::{AcquisitionError, AcquisitionKey, HttpAcquisitionRequest, SourceUri},
    local_authority::{ProvisioningKey, provision_local_scope},
    store::StoreOwner,
};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::jobs::JobState;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(future)
}

// A previously restored session is an input condition, never a cached permit.
// Only ordinary completed lifecycle operations and owned synthetic state are used.
#[test]
fn cancellation_observes_completed_session_lifecycle_and_current_authority() {
    for lifecycle in [
        "current",
        "logout",
        "password_revision",
        "grant_revocation",
        "operator_denial",
        "foreign_service",
        "expiry",
    ] {
        let directory = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            directory.path(),
            &ProvisioningKey::parse("job-cancel-lifecycle").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(directory.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let credentials = CredentialService::new(owner.client(), NonZeroU16::MIN).unwrap();
        block_on(async {
            let name = LoginName::parse("controller").unwrap();
            credentials
                .set_password(
                    scope.principal,
                    &name,
                    0,
                    Password::new(b"synthetic lifecycle passphrase".to_vec()).unwrap(),
                )
                .await
                .unwrap();
            owner
                .client()
                .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let job = owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("job-cancel-lifecycle").unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/owned".into()).unwrap(),
                        128,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::MIN,
                )
                .await
                .unwrap()
                .record
                .id;
            // Leave setup margin across a whole-second wall-clock boundary.
            // The expiry branch still checks denial after fixed absolute expiry.
            let lifetime = if lifecycle == "expiry" { 5 } else { 3600 };
            let sessions =
                SessionService::new(credentials.clone(), Duration::from_secs(lifetime)).unwrap();
            let token = sessions
                .login(
                    &name,
                    Password::new(b"synthetic lifecycle passphrase".to_vec()).unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            let current = sessions.resume(&token).await.unwrap().unwrap_or_else(|| {
                panic!("new {lifecycle} fixture must restore before its lifecycle step")
            });
            let other =
                SessionService::new(credentials.clone(), Duration::from_secs(3600)).unwrap();
            match lifecycle {
                "logout" => sessions.logout(&token).await.unwrap(),
                "password_revision" => {
                    credentials
                        .set_password(
                            scope.principal,
                            &name,
                            1,
                            Password::new(b"synthetic replacement passphrase".to_vec()).unwrap(),
                        )
                        .await
                        .unwrap();
                }
                "grant_revocation" => {
                    owner
                        .client()
                        .revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
                        .await
                        .unwrap();
                }
                "expiry" => {
                    tokio::time::sleep(Duration::from_secs(6)).await;
                    assert!(now().unwrap() >= current.binding.expires_at);
                }
                _ => {}
            }
            let service = if lifecycle == "foreign_service" {
                &other
            } else {
                &sessions
            };
            let result = service
                .cancel_http_job(&current, scope.library, lifecycle != "operator_denial", job)
                .await;
            if lifecycle == "current" {
                assert_eq!(result.unwrap().unwrap().snapshot.state, JobState::Cancelled);
                let repeated = sessions
                    .cancel_http_job(&current, scope.library, true, job)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(repeated.snapshot.state, JobState::Cancelled);
                assert_eq!(repeated.snapshot.attempts, 0);
            } else {
                assert!(
                    matches!(
                        result,
                        Err(RequestError::Operation(AcquisitionError::Denied))
                    ),
                    "{lifecycle}"
                );
                // Grant revocation does not authorize even a fresh observation.
                if lifecycle == "grant_revocation" {
                    owner
                        .client()
                        .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                        .await
                        .unwrap();
                }
                let unchanged = owner
                    .client()
                    .inspect_acquisition(scope.principal, scope.library, true, job)
                    .await
                    .unwrap()
                    .unwrap();
                assert!(
                    matches!(unchanged.snapshot.state, JobState::Ready { .. }),
                    "{lifecycle}"
                );
                assert_eq!(unchanged.snapshot.attempts, 0);
            }
            drop(current);
            drop(sessions);
            drop(other);
            owner.shutdown().await.unwrap();
        });
    }
}
