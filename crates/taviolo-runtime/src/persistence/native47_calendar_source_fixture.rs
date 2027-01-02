//! Genuine accepted47 owned policy, interest and retained calendar history capture.
use std::{io::Write, path::Path};

pub(in crate::persistence) fn restore(root: &Path) {
    let text = include_str!("../../tests/fixtures/native-v47-calendar-source-base.json");
    assert!(text.len() < 3_500_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        value["format"],
        "taviolo-native-v47-calendar-source-base-v1"
    );
    assert_eq!(value["native_format"], 47);
    assert_eq!(
        value["source_commit"],
        "cd14caf43df8fd31a703cf717bc2858fc68ce94a"
    );
    assert_eq!(
        value["source_tree"],
        "200b9bfa3f0e7bde8655d97dae1ffaffb2baa330"
    );
    assert_eq!(
        value["accepted_main"],
        "3dd349471e36465e3408ae442a4db3cfd6c298bf"
    );
    assert_eq!(value["synthetic_key_material"], true);
    assert_eq!(value["owned_loopback_only"], true);
    assert_eq!(value["principal"], 2);
    assert_eq!(value["library"], 2);
    assert_eq!(value["actual_offline_bytes"], 48);
    let directories = value["directories"].as_array().unwrap();
    assert_eq!(
        directories,
        &["content-v1", "content-v1/objects", "content-v1/staging"]
    );
    for name in directories {
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let mut builder = builder;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(root.join(name.as_str().unwrap())).unwrap();
    }
    let files = value["files"].as_object().unwrap();
    assert_eq!(files.len(), 5);
    for (name, encoded) in files {
        assert!(["state.sqlite3", "acquisition.key", "instance.lock", "content-v1/identity", "content-v1/objects/52471694fa2f0718ba1e400b4b4850683418fcba5317f2793761f29f1e508009"].contains(&name.as_str()));
        let text = encoded.as_str().unwrap();
        assert_eq!(text.len() % 2, 0);
        assert!(text.bytes().all(|b| b.is_ascii_hexdigit()));
        let bytes = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>();
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if name == "state.sqlite3" {
                0o644
            } else {
                0o600
            });
        }
        let mut file = options.open(root.join(name)).unwrap();
        file.write_all(&bytes).unwrap();
        file.sync_all().unwrap();
    }
}

// Every original47 column and the complete47 immutable ledger prefix.
pub(in crate::persistence) async fn rows(
    c: &mut sqlx::SqliteConnection,
) -> Vec<(&'static str, Vec<Vec<String>>)> {
    use sqlx::Row;
    let mut rows = super::native46_cycle_fixture::rows(c).await;
    let values = sqlx::query("SELECT quote(version),quote(description),quote(installed_on),quote(success),quote(checksum),quote(execution_time) FROM _sqlx_migrations WHERE version<=47 ORDER BY version").fetch_all(&mut *c).await.unwrap().into_iter().map(|r| (0..r.columns().len()).map(|i|r.try_get::<String,_>(i).unwrap()).collect()).collect();
    rows.iter_mut()
        .find(|r| r.0 == "_sqlx_migrations")
        .unwrap()
        .1 = values;
    rows
}

// Hand-declared additive48 metadata, independent of SQLite's schema enumeration.
pub(in crate::persistence) fn declared48_objects() -> Vec<(&'static str, &'static str, &'static str)>
{
    vec![
        (
            "index",
            "sqlite_autoindex_recurring_calendar_source_bindings_1",
            "recurring_calendar_source_bindings",
        ),
        (
            "table",
            "recurring_calendar_source_bindings",
            "recurring_calendar_source_bindings",
        ),
        (
            "trigger",
            "calendar_source_binding_fixed",
            "recurring_calendar_source_bindings",
        ),
        (
            "trigger",
            "calendar_source_binding_insert",
            "recurring_calendar_source_bindings",
        ),
        (
            "trigger",
            "calendar_source_binding_retained",
            "recurring_calendar_source_bindings",
        ),
        (
            "trigger",
            "calendar_source_decision_reserved",
            "calendar_decisions",
        ),
        (
            "trigger",
            "feed_calendar_binding_exclusive",
            "recurring_feed_schedule_bindings",
        ),
        (
            "trigger",
            "opds12_calendar_binding_exclusive",
            "recurring_opds12_schedule_bindings",
        ),
        (
            "trigger",
            "opds2_calendar_binding_exclusive",
            "recurring_opds2_schedule_bindings",
        ),
    ]
}
pub(in crate::persistence) type SourceForeignKey = (
    String,
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
);
pub(in crate::persistence) fn declared48_foreign_keys() -> Vec<SourceForeignKey> {
    [
        (0, "discovery_sources", "source_id"),
        (1, "calendar_schedules", "schedule_id"),
        (2, "recurring_interests", "interest_id"),
    ]
    .into_iter()
    .map(|(id, parent, column)| {
        (
            "recurring_calendar_source_bindings".to_owned(),
            id,
            0,
            parent.to_owned(),
            column.to_owned(),
            Some("id".to_owned()),
            "NO ACTION".to_owned(),
            "RESTRICT".to_owned(),
            "NONE".to_owned(),
        )
    })
    .collect()
}
