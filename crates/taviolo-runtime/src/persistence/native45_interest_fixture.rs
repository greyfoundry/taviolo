//! Genuine accepted45 owned profile, interest and calendar history capture.
use std::{io::Write, path::Path};

pub(in crate::persistence) fn restore(root: &Path) {
    let text = include_str!("../../tests/fixtures/native-v45-calendar-interest-base.json");
    assert!(text.len() < 3_300_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        value["format"],
        "taviolo-native-v45-calendar-interest-base-v1"
    );
    assert_eq!(value["native_format"], 45);
    assert_eq!(
        value["source_commit"],
        "1b54fab608ac7d9a8dadae1c861d781dd19ccf1a"
    );
    assert_eq!(
        value["source_tree"],
        "f24f16d5b002d781e6520484c0f93f6439c4b07f"
    );
    assert_eq!(
        value["accepted_main"],
        "0ffa49c89e6bd10045348fd0678703cffadb37a8"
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

// Fixed original-format projections: no current schema discovery or rewriting.
pub(in crate::persistence) async fn rows(
    c: &mut sqlx::SqliteConnection,
) -> Vec<(&'static str, Vec<Vec<String>>)> {
    use sqlx::Row;
    let mut rows = super::native44_profile_fixture::rows(c).await;
    for (name, query) in [
        (
            "_sqlx_migrations",
            "SELECT quote(version),quote(description),quote(installed_on),quote(success),quote(checksum),quote(execution_time) FROM _sqlx_migrations WHERE version<=45 ORDER BY version",
        ),
        (
            "profile_revisions_v4",
            "SELECT quote(library_id),quote(profile_key),quote(revision),quote(schema_version),quote(parallelism),quote(cadence_kind),quote(poll_seconds),quote(poll_catch_up),quote(calendar_definition),quote(recurring_item_limit),quote(backfill_kind),quote(backfill_admission_limit),quote(backfill_selection_limit),quote(candidate_order),quote(parent_key),quote(parent_revision) FROM profile_revisions_v4 ORDER BY library_id,profile_key,revision",
        ),
    ] {
        let values = sqlx::query(query)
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
        if let Some(existing) = rows.iter_mut().find(|r| r.0 == name) {
            existing.1 = values;
        } else {
            rows.push((name, values));
        }
    }
    rows.sort_by_key(|r| r.0);
    rows
}

/// Preserve every original field while explicitly expecting both new columns
/// to be NULL for legacy history. Observations still include all current columns.
pub(in crate::persistence) fn legacy_rows_after46(
    before: &[(String, Vec<String>)],
) -> Vec<(String, Vec<String>)> {
    let mut expected = before.to_vec();
    let (_, revisions) = expected
        .iter_mut()
        .find(|(name, _)| name == "recurring_interest_revisions")
        .expect("populated original interest table");
    for row in revisions {
        let fields: Vec<_> = row.split('|').collect();
        assert_eq!(fields.len(), 15);
        assert_eq!(fields[2], "1");
        row.push_str("|NULL|NULL");
    }
    expected
}
