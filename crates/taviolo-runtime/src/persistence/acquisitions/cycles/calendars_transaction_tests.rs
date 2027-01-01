//! A successful calendar operation remains owned by its caller's transaction.
use super::*;
use crate::persistence::{
    StateAuthority,
    local_authority::{ProvisioningKey, provision_local_scope},
};
use sqlx::{ConnectOptions, Connection};
use taviolo_core::subscriptions::calendars::{
    CalendarCadence, CalendarCatchUp, CalendarDate, CalendarFold, CalendarGap, CalendarRules,
    CalendarTime,
};

#[test]
fn successful_calendar_decision_and_cycle_roll_back_with_the_callers_transaction() {
    let root = tempfile::tempdir().unwrap();
    let provisioned = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("calendar-transaction").unwrap(),
    )
    .unwrap();
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
        let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();
        let scope=Scope::new(provisioned.principal,provisioned.library,true).unwrap();
        let rules=BundledCalendarRules::load("UTC").unwrap();
        let policy=CalendarPolicy::new(CalendarDefinition { anchor:CalendarDate::new(2024,1,1).unwrap(),
            time:CalendarTime::new(0,0,0).unwrap(),cadence:CalendarCadence::Daily { every:NonZeroU16::MIN },
            zone:rules.reference().clone(),catch_up:CalendarCatchUp::All,gap:CalendarGap::Skip,fold:CalendarFold::Both },
            rules.snapshot_v1(),NonZeroU32::new(4).unwrap()).unwrap();
        let saved=revise(&mut c,scope,&CalendarScheduleKey::parse("transaction").unwrap(),0,policy).await.unwrap();
        let reference=saved.schedule.reference;
        let input=CalendarDecisionInput { schedule:reference,previous:None,observed_at:1704067200,slots:NonZeroU16::MIN };
        let mut transaction=c.begin().await.unwrap();
        let receipt=next(&mut transaction,scope,input).await.unwrap();
        assert!(!receipt.replayed);assert_eq!(receipt.position.sequence.get(),1);
        assert_eq!(receipt.occurrence.unwrap().tick,0);assert!(receipt.cycle.is_some());
        let before=read(&mut transaction,scope,reference).await.unwrap().unwrap();
        assert_eq!(before.position,Some(receipt.position));assert_eq!(before.last,receipt.last);
        transaction.rollback().await.unwrap();
        let after=read(&mut c,scope,reference).await.unwrap().unwrap();
        assert_eq!(after,saved.schedule);
        let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM calendar_decisions),(SELECT count(*) FROM discovery_cycles)")
            .fetch_one(&mut c).await.unwrap();
        assert_eq!(counts,(0,0));
        let mut transaction=c.begin().await.unwrap();
        let retry=next(&mut transaction,scope,input).await.unwrap();
        assert!(!retry.replayed);assert_eq!(retry.position,receipt.position);
        transaction.commit().await.unwrap();
        let replay=next(&mut c,scope,input).await.unwrap();assert!(replay.replayed);
        assert_eq!(replay.cycle,retry.cycle);assert_eq!(replay.last,retry.last);
        c.close().await.unwrap();
    });
}
