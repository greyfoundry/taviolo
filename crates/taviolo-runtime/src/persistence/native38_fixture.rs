//! Actual accepted38 owned XML observation, produced only after joined test shutdown.
use std::{io::Write, path::Path};
pub(in crate::persistence) fn restore(root: &Path) -> serde_json::Value {
    let text = include_str!("../../tests/fixtures/native-v38.json");
    assert!(text.len() < 3_000_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["format"], "taviolo-native-v38-fixture");
    assert_eq!(
        value["source_commit"],
        "f8c50173ef0a1ff0c9b0d67b9c6e7fda99bce2dc"
    );
    assert_eq!(
        value["source_tree"],
        "7888f59f312076f144bdb69c3467dba7f3924d7a"
    );
    assert_eq!(value["synthetic_key_material"], true);
    assert_eq!(value["owned_loopback_only"], true);
    let files = value["files"].as_object().unwrap();
    assert_eq!(files.len(), 3);
    for (name, encoded) in files {
        assert!(["state.sqlite3", "acquisition.key", "instance.lock"].contains(&name.as_str()));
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
            options.mode(0o600);
        }
        let mut file = options.open(root.join(name)).unwrap();
        file.write_all(&bytes).unwrap();
        file.sync_all().unwrap();
    }
    value
}
