//! Genuine accepted42 native XML pending charge and actual offline asset, exported after positive closes.
use std::{io::Write, path::Path};
pub(in crate::persistence) fn restore(root: &Path) -> serde_json::Value {
    let text = include_str!("../../tests/fixtures/native-v42.json");
    assert!(text.len() < 3_100_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["format"], "taviolo-native-v42-fixture");
    assert_eq!(
        value["source_commit"],
        "38ad4b0ddb1f293e229213a802520d68dfe1f98a"
    );
    assert_eq!(
        value["source_tree"],
        "5f9287473c7f91cf9cae5646419b5ae20c32fcbf"
    );
    assert_eq!(value["synthetic_key_material"], true);
    assert_eq!(value["owned_loopback_only"], true);
    assert_eq!(value["actual_offline_bytes"], 32);
    let files = value["files"].as_object().unwrap();
    assert_eq!(files.len(), 5);
    for (name, encoded) in files {
        assert!(["state.sqlite3", "acquisition.key", "instance.lock", "content-v1/identity", "content-v1/objects/283f4698a9d73fd16c02ef3baafe33f225d319d58aaf668d764b33037992e470"].contains(&name.as_str()));
        let text = encoded.as_str().unwrap();
        assert_eq!(text.len() % 2, 0);
        assert!(text.bytes().all(|b| b.is_ascii_hexdigit()));
        let bytes = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>();
        let target = root.join(name);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(target).unwrap();
        file.write_all(&bytes).unwrap();
        file.sync_all().unwrap();
    }
    value
}
