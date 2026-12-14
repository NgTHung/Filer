use std::path::PathBuf;

use filer_core::{LocationRef, NodeEntry};

#[test]
fn fast_listing_uses_platform_hidden_convention() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let file_type = std::fs::metadata(source)
        .expect("the crate manifest should be available")
        .file_type();
    let entry = NodeEntry::from_dir_entry(PathBuf::from(".gitignore"), file_type);

    #[cfg(unix)]
    assert!(entry.meta.hidden);

    #[cfg(not(unix))]
    assert!(!entry.meta.hidden);
}

#[test]
fn node_entry_expands_home_relative_paths() {
    const TEST_HOME: &str = "FILER_NODE_ENTRY_TEST_HOME";

    if let Some(home) = std::env::var_os(TEST_HOME) {
        let entry = NodeEntry::from_path(PathBuf::from("~").join("entry.txt")).unwrap();
        assert_eq!(
            entry.location,
            LocationRef::local(PathBuf::from(home).join("entry.txt"))
        );
        assert_eq!(entry.size, 5);
        return;
    }

    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("entry.txt"), b"entry").unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "node_entry_expands_home_relative_paths",
            "--nocapture",
        ])
        .env("HOME", home.path())
        .env(TEST_HOME, home.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
