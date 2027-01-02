//! Genuine accepted44 owned profile, interest and calendar history capture.
use std::{io::Write, path::Path};

pub(in crate::persistence) fn restore(root: &Path) {
    let text = include_str!("../../tests/fixtures/native-v44-profiles.json");
    assert!(text.len() < 3_300_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        value["format"],
        "taviolo-native-v44-profile-history-fixture"
    );
    assert_eq!(value["native_format"], 44);
    assert_eq!(
        value["source_commit"],
        "96b992c19c7a1e4e744904fdc193b6f3caf45eff"
    );
    assert_eq!(
        value["source_tree"],
        "e235b978c9ae89d5b1359544ca60b02f43834d25"
    );
    assert_eq!(
        value["accepted_main"],
        "06ae589872b3e3e0eb7a000181f36cd8bfb36e14"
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

// Preserve every original43 column, extending only the frozen ledger prefix and
// adding fixed44 column queries; no current-format projection is involved.
pub(in crate::persistence) async fn rows(
    c: &mut sqlx::SqliteConnection,
) -> Vec<(&'static str, Vec<Vec<String>>)> {
    use sqlx::Row;
    let mut rows = super::native43_fixture::rows(c).await;
    const LEDGER: &str = "SELECT quote(version),quote(description),quote(installed_on),quote(success),quote(checksum),quote(execution_time) FROM _sqlx_migrations WHERE version<=44 ORDER BY version";
    let ledger = sqlx::query(LEDGER)
        .fetch_all(&mut *c)
        .await
        .unwrap()
        .into_iter()
        .map(|row| {
            (0..row.columns().len())
                .map(|i| row.try_get::<String, _>(i).unwrap())
                .collect()
        })
        .collect();
    rows.iter_mut()
        .find(|r| r.0 == "_sqlx_migrations")
        .unwrap()
        .1 = ledger;
    const QUERIES: &[(&str, &str)] = &[
        (
            "calendar_decisions",
            "SELECT quote(\"schedule_id\"),quote(\"revision\"),quote(\"sequence\"),quote(\"previous_sequence\"),quote(\"observed_at\"),quote(\"slot_budget\"),quote(\"examined_slots\"),quote(\"skipped_gap_slots\"),quote(\"skipped_month_slots\"),quote(\"coalesced\"),quote(\"occurrence_json\"),quote(\"tick\"),quote(\"part\"),quote(\"last_occurrence_sequence\"),quote(\"state_json\"),quote(\"cycle_id\") FROM \"calendar_decisions\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16",
        ),
        (
            "calendar_positions",
            "SELECT quote(\"schedule_id\"),quote(\"revision\"),quote(\"last_decision\") FROM \"calendar_positions\" ORDER BY 1,2,3",
        ),
        (
            "calendar_schedule_revisions",
            "SELECT quote(\"schedule_id\"),quote(\"revision\"),quote(\"definition\"),quote(\"rules_release\"),quote(\"rules_tzif\"),quote(\"item_limit\") FROM \"calendar_schedule_revisions\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "calendar_schedules",
            "SELECT quote(\"id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"schedule_key\"),quote(\"head_revision\") FROM \"calendar_schedules\" ORDER BY 1,2,3,4,5",
        ),
    ];
    for &(name, sql) in QUERIES {
        let values = sqlx::query(sql)
            .fetch_all(&mut *c)
            .await
            .unwrap()
            .into_iter()
            .map(|row| {
                (0..row.columns().len())
                    .map(|i| row.try_get::<String, _>(i).unwrap())
                    .collect()
            })
            .collect();
        rows.push((name, values));
    }
    rows.sort_by_key(|r| r.0);
    rows
}
