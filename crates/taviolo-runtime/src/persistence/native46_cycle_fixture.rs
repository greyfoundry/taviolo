//! Genuine accepted46 owned cycle, profile, interest and calendar history capture.
use std::{io::Write, path::Path};

pub(in crate::persistence) fn restore(root: &Path) {
    let text = include_str!("../../tests/fixtures/native-v46-cycle-preference-base.json");
    assert!(text.len() < 3_300_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        value["format"],
        "taviolo-native-v46-cycle-preference-base-v1"
    );
    assert_eq!(value["native_format"], 46);
    assert_eq!(
        value["source_commit"],
        "0483c9e97c2a8386ce45e66354aaed4d1c2c91ec"
    );
    assert_eq!(
        value["source_tree"],
        "997aaf201d5f62af07d0541796e92f64d540af72"
    );
    assert_eq!(
        value["accepted_main"],
        "e336831cdf85603aaf4535e64a85d975117fe0d4"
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

// All original46 columns and the complete immutable ledger prefix.
pub(in crate::persistence) async fn rows(
    c: &mut sqlx::SqliteConnection,
) -> Vec<(&'static str, Vec<Vec<String>>)> {
    use sqlx::Row;
    let mut rows = super::native45_interest_fixture::rows(c).await;
    for (name, query) in [
        (
            "_sqlx_migrations",
            "SELECT quote(version),quote(description),quote(installed_on),quote(success),quote(checksum),quote(execution_time) FROM _sqlx_migrations WHERE version<=46 ORDER BY version",
        ),
        (
            "recurring_interest_revisions",
            "SELECT quote(interest_id),quote(revision),quote(schema_version),quote(library_id),quote(enabled),quote(profile_key),quote(profile_revision),quote(poll_seconds),quote(poll_catch_up),quote(recurring_item_limit),quote(backfill_kind),quote(backfill_admission_limit),quote(backfill_selection_limit),quote(candidate_order),quote(registered_at),quote(cadence_kind),quote(calendar_definition) FROM recurring_interest_revisions ORDER BY interest_id,revision",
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
        rows.iter_mut().find(|r| r.0 == name).unwrap().1 = values;
    }
    rows
}
