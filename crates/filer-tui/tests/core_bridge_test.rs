use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use filer_core::{FilerCore, LocationRef};
use filer_tui::model::{DirectoryListing, Effect, Message, Model};
use filer_tui::update::{init, update};
use filer_tui::utils::{handshake, to_command};

/// A folder under the system temp dir, removed when the test ends.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("filer-tui-{name}-{}", std::process::id()));
        // A leftover from an aborted run would change the listing.
        let _ = fs::remove_dir_all(&path);
        if let Err(error) = fs::create_dir_all(path.join("sub")) {
            panic!("cannot create fixture: {error}");
        }
        for file in ["b.txt", "a.txt", ".hidden"] {
            if let Err(error) = fs::write(path.join(file), "") {
                panic!("cannot create fixture file {file}: {error}");
            }
        }
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn loaded_names(model: &Model) -> Option<Vec<&str>> {
    match &model.listing {
        DirectoryListing::Loaded(listing) => Some(
            listing
                .entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect(),
        ),
        _ => None,
    }
}

#[tokio::test]
async fn startup_effects_load_a_sorted_first_page_from_core() {
    let fixture = Fixture::new("startup");
    let core = FilerCore::with_defaults();
    let events = core.event_receiver();
    let session = match handshake(&core, &events).await {
        Ok(session) => session,
        Err(error) => panic!("handshake failed: {error}"),
    };

    let (mut model, effects) = init(LocationRef::local(&fixture.0));
    for effect in effects {
        if let Effect::Core(effect) = effect
            && let Err(error) = core.send(to_command(*effect, session))
        {
            panic!("core rejected a startup command: {error}");
        }
    }

    // The timeout only guards against a hang; the loop ends on the event itself.
    let loaded = tokio::time::timeout(Duration::from_secs(5), async {
        while loaded_names(&model).is_none() {
            match events.recv_async().await {
                Ok(event) => {
                    update(&mut model, Message::Core(Box::new(event)));
                }
                Err(error) => panic!("core event channel closed: {error}"),
            }
        }
    })
    .await;

    assert!(loaded.is_ok(), "the first page never arrived");
    assert_eq!(loaded_names(&model), Some(vec!["sub", "a.txt", "b.txt"]));
    assert_eq!(model.pending, None);
    if let Err(error) = core.shutdown().await {
        panic!("core shutdown failed: {error}");
    }
}
