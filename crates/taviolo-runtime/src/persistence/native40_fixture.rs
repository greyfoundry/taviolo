//! Genuine accepted40 original XML charge and actual offline asset, exported after positive closes.
use std::{io::Write, path::Path};
pub(in crate::persistence) fn restore(root: &Path) -> serde_json::Value {
    let text = include_str!("../../tests/fixtures/native-v40.json");
    assert!(text.len() < 3_000_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["format"], "taviolo-native-v40-fixture");
    assert_eq!(
        value["source_commit"],
        "99c59bb3de171bc9044c0f1ef1d9d9922bbc0d93"
    );
    assert_eq!(
        value["source_tree"],
        "aed505e6235f042896aceccf11a100cf2aae2969"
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
