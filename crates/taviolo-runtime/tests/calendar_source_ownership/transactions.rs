
fn fixture_sql(root: &std::path::Path, query: String) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
            .build()
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
}
fn reservation_counts(root: &std::path::Path) -> (i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let counts=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_calendar_source_bindings),(SELECT count(*) FROM calendar_binding_observer)").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        counts
    })
}
#[test]
fn failed_and_ignored_calendar_reservation_writes_roll_back_all_observer_effects_before_acknowledgement()
 {
    for mode in ["failed", "ignored"] {
        let f = fixture();
        block_on(f.owner.shutdown()).unwrap();
        fixture_sql(
            f.root.path(),
            "CREATE TABLE calendar_binding_observer(value INTEGER NOT NULL)".to_owned(),
        );
        let failure = if mode == "failed" {
            "RAISE(ABORT,'owned statement fault')"
        } else {
            "RAISE(IGNORE)"
        };
        fixture_sql(
            f.root.path(),
            format!(
                "CREATE TRIGGER calendar_binding_fault BEFORE INSERT ON recurring_calendar_source_bindings BEGIN INSERT INTO calendar_binding_observer VALUES(1); SELECT {failure}; END"
            ),
        );
        let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.bind_recurring_calendar_source_schedule(
                    f.s.principal,
                    f.s.library,
                    true,
                    f.interest,
                    f.schedule,
                    RecurringCalendarSourceFamily::Feed
                )
                .await,
                Err(RequestError::Operation(if mode == "failed" {
                    AcquisitionError::Storage
                } else {
                    AcquisitionError::Integrity
                }))
            );
            assert!(
                c.inspect_recurring_calendar_source_schedule(
                    f.s.principal,
                    f.s.library,
                    true,
                    f.interest
                )
                .await
                .unwrap()
                .is_none()
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(reservation_counts(f.root.path()), (0, 0));
        fixture_sql(
            f.root.path(),
            "DROP TRIGGER calendar_binding_fault".to_owned(),
        );
        let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            let saved = c
                .bind_recurring_calendar_source_schedule(
                    f.s.principal,
                    f.s.library,
                    true,
                    f.interest,
                    f.schedule,
                    RecurringCalendarSourceFamily::Feed,
                )
                .await
                .unwrap();
            assert!(!saved.replayed);
            assert!(
                c.bind_recurring_calendar_source_schedule(
                    f.s.principal,
                    f.s.library,
                    true,
                    f.interest,
                    f.schedule,
                    RecurringCalendarSourceFamily::Feed
                )
                .await
                .unwrap()
                .replayed
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(reservation_counts(f.root.path()), (1, 0));
    }
}
#[test]
fn calendar_reservation_deferred_commit_is_unknown_and_cold_exact_retry_does_not_adopt_partial_state()
 {
    let f = fixture();
    block_on(f.owner.shutdown()).unwrap();
    fixture_sql(f.root.path(),"CREATE TABLE calendar_binding_observer(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED)".to_owned());
    fixture_sql(f.root.path(),"CREATE TRIGGER calendar_binding_fault AFTER INSERT ON recurring_calendar_source_bindings BEGIN INSERT INTO calendar_binding_observer VALUES(9223372036854775807); END".to_owned());
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .bind_recurring_calendar_source_schedule(
                    f.s.principal,
                    f.s.library,
                    true,
                    f.interest,
                    f.schedule,
                    RecurringCalendarSourceFamily::Opds2
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::OutcomeUnknown))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(reservation_counts(f.root.path()), (0, 0));
    fixture_sql(
        f.root.path(),
        "DROP TRIGGER calendar_binding_fault".to_owned(),
    );
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest
            )
            .await
            .unwrap()
            .is_none()
        );
        let fresh = c
            .bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Opds2,
            )
            .await
            .unwrap();
        assert!(!fresh.replayed);
        let retry = c
            .bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Opds2,
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.binding, fresh.binding);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(reservation_counts(f.root.path()), (1, 0));
    assert!(!f.root.path().join("acquisition.key").exists());
}
#[test]
fn original_calendar_reservation_requires_current_grants_and_keeps_metadata_scoped_after_reopen() {
    let f = fixture();
    let original = block_on(async {
        let c = f.owner.client();
        let saved = c
            .bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Opds12,
            )
            .await
            .unwrap();
        c.revoke_local_grant(f.s.principal, f.s.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(matches!(
            c.inspect_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        assert!(matches!(
            c.bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Opds12
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        f.owner.shutdown().await.unwrap();
        saved.binding
    });
    let other = provision_local_scope(
        f.root.path(),
        &ProvisioningKey::parse("other-calendar-scope").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(other.principal, other.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(
            c.inspect_recurring_calendar_source_schedule(
                other.principal,
                other.library,
                true,
                f.interest
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(matches!(
            c.bind_recurring_calendar_source_schedule(
                other.principal,
                other.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Opds12
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CalendarNotFound))
        ));
        c.grant_local_action(f.s.principal, f.s.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest
            )
            .await
            .unwrap(),
            Some(original)
        );
        owner.shutdown().await.unwrap();
    });
}
