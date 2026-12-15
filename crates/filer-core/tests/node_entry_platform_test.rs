use std::path::PathBuf;
use std::process::Command;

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

#[cfg(windows)]
#[test]
fn node_entry_displays_an_unpaired_surrogate_and_preserves_the_path() {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    let directory = tempfile::tempdir().unwrap();
    let name = OsString::from_wide(&[0xD800, b'.' as u16, b't' as u16, b'x' as u16, b't' as u16]);
    let path = directory.path().join(name);
    std::fs::write(&path, b"entry").unwrap();
    let metadata = std::fs::metadata(&path).unwrap();
    let file_type = metadata.file_type();

    for entry in [
        NodeEntry::from_metadata(metadata, path.clone()).unwrap(),
        NodeEntry::from_dir_entry(path.clone(), file_type),
    ] {
        assert_eq!(entry.name, "\u{fffd}.txt");
        let local_path = entry
            .location
            .descriptor()
            .unwrap()
            .as_local_path()
            .unwrap();
        assert_eq!(local_path, path);
        assert_eq!(std::fs::read(local_path).unwrap(), b"entry");
    }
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
    run_isolated("node_entry_expands_home_relative_paths", |command| {
        command.env("HOME", home.path()).env(TEST_HOME, home.path());
    });
}

#[test]
fn node_entry_resolves_directory_names_for_dot_paths() {
    const TEST_CWD: &str = "FILER_NODE_ENTRY_TEST_CWD";

    if std::env::var_os(TEST_CWD).is_some() {
        for path in [PathBuf::from("."), PathBuf::from("child").join("..")] {
            let entry = NodeEntry::from_path(path.clone()).unwrap();
            assert_eq!(entry.location, LocationRef::local(&path));
            assert_eq!(entry.name, ".hidden", "{path:?}");
            assert!(entry.is_dir());
            #[cfg(unix)]
            assert!(entry.meta.hidden, "{path:?}");
        }
        return;
    }

    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join(".hidden");
    std::fs::create_dir_all(directory.join("child")).unwrap();
    run_isolated(
        "node_entry_resolves_directory_names_for_dot_paths",
        |command| {
            command.current_dir(&directory).env(TEST_CWD, "1");
        },
    );
}

fn run_isolated(test: &str, configure: impl FnOnce(&mut Command)) {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", test, "--nocapture"]);
    configure(&mut command);
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
