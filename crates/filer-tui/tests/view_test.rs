mod support;

use filer_core::RequestId;
use filer_tui::model::{DirectoryListing, Model};
use filer_tui::update::update;

use support::{core, dir, file, page_loaded, render};

fn screen(model: &Model) -> String {
    render(model, 40, 10).join("\n")
}

#[test]
fn loading_is_shown_before_the_first_page() {
    let model = Model::default();

    assert!(screen(&model).contains("LOADING"));
}

#[test]
fn loaded_entries_are_listed_by_name() {
    let request = RequestId::new();
    let mut model = Model {
        pending: Some(request),
        ..Model::default()
    };
    update(
        &mut model,
        core(page_loaded(request, &[dir("src"), file("tài liệu.md")])),
    );

    let screen = screen(&model);

    assert!(screen.contains("src"));
    assert!(screen.contains("tài liệu.md"));
}

#[test]
fn a_failed_load_does_not_show_loading() {
    let model = Model {
        listing: DirectoryListing::Failed("Permission denied: /test".to_string()),
        ..Model::default()
    };

    assert!(!screen(&model).contains("LOADING"));
}
