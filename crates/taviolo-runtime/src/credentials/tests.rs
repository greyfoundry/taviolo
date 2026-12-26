use super::*;
use crate::persistence::local_authority::{ProvisioningKey, provision_local_scope};
use std::sync::mpsc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(30);
fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn poll_once<F: Future>(future: std::pin::Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}
fn password(value: &str) -> Password {
    Password::new(value.as_bytes().to_vec()).unwrap()
}

#[test]
fn cancelled_work_keeps_capacity_until_the_actual_owned_operation_finishes() {
    let work = PasswordWork::new(NonZeroU16::new(1).unwrap()).unwrap();
    let clone = work.clone();
    let (entered, ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let mut result = Box::pin(work.execute(move || {
        entered.send(()).unwrap();
        wait.recv_timeout(DEADLINE).unwrap();
        Ok(1)
    }));
    assert!(poll_once(result.as_mut()).is_pending());
    ready.recv_timeout(DEADLINE).unwrap();
    drop(result);
    assert_eq!(
        block_on(clone.execute(|| Ok(2))),
        Err(CredentialError::Busy)
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + DEADLINE;
    loop {
        match block_on(clone.execute(|| Ok(3))) {
            Ok(3) => break,
            Err(CredentialError::Busy) if Instant::now() < deadline => std::thread::yield_now(),
            other => panic!("password capacity did not recover: {other:?}"),
        }
    }
}

#[test]
fn worker_panic_is_redacted_and_releases_its_capacity() {
    let work = PasswordWork::new(NonZeroU16::new(1).unwrap()).unwrap();
    let error = block_on(work.execute::<(), _>(|| panic!("injected synthetic worker failure")))
        .unwrap_err();
    assert_eq!(error, CredentialError::PasswordWorkFailed);
    assert_eq!(block_on(work.execute(|| Ok(7))), Ok(7));
}

#[test]
fn verified_password_is_rechecked_after_reset_revoke_reenable_and_store_shutdown() {
    for action in ["reset", "revoke", "reenable", "shutdown"] {
        let root = tempfile::tempdir().unwrap();
        let scope =
            provision_local_scope(root.path(), &ProvisioningKey::parse("race").unwrap()).unwrap();
        let mut owner = Some(StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap());
        let client = owner.as_ref().unwrap().client();
        let service = CredentialService::new(client.clone(), NonZeroU16::new(2).unwrap()).unwrap();
        let name = LoginName::parse("racing-user").unwrap();
        block_on(service.set_password(
            scope.principal,
            &name,
            0,
            password("synthetic race password"),
        ))
        .unwrap();
        let (entered, ready) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        *service.after_verify.lock().unwrap() = Some(VerifyCheckpoint {
            entered,
            release: wait,
        });
        std::thread::scope(|threads| {
            let pending = threads.spawn(|| {
                block_on(service.authenticate(&name, password("synthetic race password")))
            });
            ready
                .recv_timeout(DEADLINE)
                .expect("real password verified checkpoint deadline");
            // Native state remains responsive while the expensive-work lease is held.
            assert!(
                block_on(client.check_local_authority(
                    scope.principal,
                    scope.library,
                    taviolo_core::security::Action::ReadCatalogue,
                    true
                ))
                .unwrap()
            );
            match action {
                "reset" => {
                    block_on(service.set_password(
                        scope.principal,
                        &name,
                        1,
                        password("synthetic replacement"),
                    ))
                    .unwrap();
                }
                "revoke" => {
                    block_on(service.revoke_password(scope.principal, 1)).unwrap();
                }
                "reenable" => {
                    block_on(service.revoke_password(scope.principal, 1)).unwrap();
                    block_on(service.set_password(
                        scope.principal,
                        &name,
                        2,
                        password("synthetic race password"),
                    ))
                    .unwrap();
                }
                "shutdown" => {
                    block_on(owner.take().unwrap().shutdown()).unwrap();
                }
                _ => unreachable!(),
            }
            release.send(()).unwrap();
            let outcome = pending.join().unwrap();
            if action == "shutdown" {
                assert!(matches!(outcome, Err(CredentialError::Unavailable)));
            } else {
                assert!(
                    outcome.unwrap().is_none(),
                    "stale verified identity must be denied"
                );
            }
        });
        if let Some(owner) = owner {
            block_on(owner.shutdown()).unwrap();
        }
    }
}

#[test]
fn service_clones_share_the_password_limit_and_dummy_success_never_authenticates() {
    let root = tempfile::tempdir().unwrap();
    let scope =
        provision_local_scope(root.path(), &ProvisioningKey::parse("limit").unwrap()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let service = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    let clone = service.clone();
    let name = LoginName::parse("limited").unwrap();
    block_on(service.set_password(scope.principal, &name, 0, password("synthetic password")))
        .unwrap();
    let (entered, ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    *service.after_verify.lock().unwrap() = Some(VerifyCheckpoint {
        entered,
        release: wait,
    });
    std::thread::scope(|threads| {
        let pending =
            threads.spawn(|| block_on(service.authenticate(&name, password("synthetic password"))));
        ready.recv_timeout(DEADLINE).unwrap();
        assert!(matches!(
            block_on(clone.authenticate(&name, password("synthetic password"))),
            Err(CredentialError::Busy)
        ));
        release.send(()).unwrap();
        assert!(pending.join().unwrap().unwrap().is_some());
    });
    let unknown = LoginName::parse("unknown").unwrap();
    assert!(
        block_on(clone.authenticate(&unknown, Password::new(DUMMY_PASSWORD.to_vec()).unwrap()))
            .unwrap()
            .is_none()
    );
    block_on(owner.shutdown()).unwrap();
}
