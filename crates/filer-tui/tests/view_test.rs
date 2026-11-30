mod support;

use filer_core::RequestId;
use filer_tui::model::{DirectoryListing, Message, Model};
use filer_tui::update::update;

use support::{core, dir, file, page_loaded, render, resize, uncorrelated_error};

fn screen(model: &Model) -> String {
    render(model, 40, 10).join("\n")
}

#[test]
fn loading_is_shown_before_the_first_page() {
    let model = Model::default();

    assert!(screen(&model).to_lowercase().contains("loading"));
}

#[test]
fn loaded_entries_are_listed_by_name() {
    let request = RequestId::new();
    let mut model = Model {
        pending: Some(request),
        ..Model::default()
    };
    resize(&mut model, 40, 10);
    update(
        &mut model,
        core(page_loaded(request, &[dir("src"), file("tài liệu.md")])),
    );

    let screen = screen(&model);

    assert!(screen.contains("src"));
    assert!(screen.contains("tài liệu.md"));
}

#[test]
fn a_failed_load_shows_why() {
    let model = Model {
        listing: DirectoryListing::Failed("Permission denied: /test".to_string()),
        ..Model::default()
    };

    let screen = screen(&model);

    assert!(screen.contains("Permission denied: /test"));
    assert!(!screen.to_lowercase().contains("loading"));
}

#[test]
fn a_notice_is_shown_over_the_listing() {
    let request = RequestId::new();
    let mut model = Model {
        pending: Some(request),
        ..Model::default()
    };
    resize(&mut model, 40, 10);
    update(&mut model, core(page_loaded(request, &[file("a.txt")])));
    update(&mut model, core(uncorrelated_error()));

    let screen = screen(&model);

    assert!(screen.contains("a.txt"));
    assert!(screen.contains("Permission denied: /test"));
}

#[test]
fn a_dismissed_notice_disappears() {
    let mut model = Model::default();
    update(&mut model, core(uncorrelated_error()));
    update(&mut model, Message::DismissNotice);

    assert!(!screen(&model).contains("Permission denied"));
}
