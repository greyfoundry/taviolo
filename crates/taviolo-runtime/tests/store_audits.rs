use std::{
    num::NonZeroU16,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use taviolo_runtime::{
    credentials::{CredentialService, LoginName, Password, sessions::SessionService},
    persistence::{
        StateAuthority,
        local_authority::{ProvisioningKey, provision_local_scope},
        local_profiles::ProfileKey,
        store::StoreOwner,
    },
};
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};

#[derive(Default)]
struct Counts([AtomicU64; 3]);
impl Counts {
    fn read(&self) -> [u64; 3] {
        std::array::from_fn(|i| self.0[i].load(Ordering::SeqCst))
    }
    fn record(&self, summary: &str) {
        let index = match summary.trim_matches('"') {
            "SELECT sqlite_version(), sqlite_source_id()" => 0,
            "PRAGMA quick_check" => 1,
            "PRAGMA foreign_key_check" => 2,
            _ => return,
        };
        self.0[index].fetch_add(1, Ordering::SeqCst);
    }
}
struct Summary<'a>(&'a Counts);
impl Visit for Summary<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "summary" {
            self.0.record(value);
        }
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "summary" {
            self.0.record(&format!("{value:?}"));
        }
    }
}
struct QueryCounts(Arc<Counts>);
impl Subscriber for QueryCounts {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.target() == "sqlx::query"
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        event.record(&mut Summary(&self.0));
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}
fn password() -> Password {
    Password::new(b"synthetic store audit passphrase".to_vec()).unwrap()
}

#[test]
fn startup_checks_are_not_repeated_by_typed_requests() {
    // The observer retains only fixed counters, never SQL or bound values.
    // This integration-test process owns one installation and one subscriber.
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("audit-fixture").unwrap(),
    )
    .unwrap();
    let counts = Arc::new(Counts::default());
    tracing::subscriber::set_global_default(QueryCounts(Arc::clone(&counts))).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let mut observations = vec![("startup", counts.read())];
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    let sessions = SessionService::new(credentials.clone(), Duration::from_secs(3600)).unwrap();
    let login = LoginName::parse("audit-user").unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            credentials
                .set_password(scope.principal, &login, 0, password())
                .await
                .unwrap();
            observations.push(("set password", counts.read()));
            let token = sessions.login(&login, password()).await.unwrap().unwrap();
            observations.push(("login", counts.read()));
            let current = sessions.resume(&token).await.unwrap().unwrap();
            assert!(sessions.is_current(&current).await.unwrap());
            observations.push(("resume and recheck", counts.read()));
            sessions.logout(&token).await.unwrap();
            assert!(sessions.resume(&token).await.unwrap().is_none());
            observations.push(("logout", counts.read()));
            let client = owner.client();
            let next = client
                .provision_local_scope(&ProvisioningKey::parse("another").unwrap())
                .await
                .unwrap();
            let key = ProfileKey::parse("balanced").unwrap();
            client
                .revise_local_profile(next.library, &key, 0, 2)
                .await
                .unwrap();
            client
                .explain_local_profile(next.library, &key, 1, None, 4)
                .await
                .unwrap();
            observations.push(("authority and profiles", counts.read()));
            owner.shutdown().await.unwrap();
        });
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
    for (operation, actual) in observations {
        assert_eq!(actual, [1, 1, 1], "full checks repeated after {operation}");
    }
}
