mod support;

use filer_core::RequestId;
use filer_tui::model::{CoreEffect, DirectoryListing, Effects, Message, Model};
use filer_tui::update::update;

use support::{
    continuation_page, core, core_effects, file, numbered, opened, page_loaded, partial_page,
};

const FIRST_PAGE: usize = 256;

/// A 12 row terminal showing the first page of a listing with more behind it.
fn long_partial_listing() -> Model {
    opened(
        |request| partial_page(request, &numbered(0, FIRST_PAGE)),
        12,
    )
    .0
}

fn page_requests(effects: &Effects) -> Vec<RequestId> {
    core_effects(effects)
        .into_iter()
        .filter_map(|effect| match effect {
            CoreEffect::LoadPage { request, .. } => Some(*request),
            _ => None,
        })
        .collect()
}

fn loaded_count(model: &Model) -> usize {
    match &model.listing {
        DirectoryListing::Loaded(listing) => listing.entries.len(),
        _ => 0,
    }
}

/// Moves to the end and returns the continuation request that produced.
fn request_next_page(model: &mut Model) -> RequestId {
    let effects = update(model, Message::CursorLast);
    match page_requests(&effects).as_slice() {
        [request] => *request,
        other => panic!("expected one page request, got {}", other.len()),
    }
}

#[test]
fn moving_near_the_end_requests_the_next_page() {
    let mut model = long_partial_listing();

    let effects = update(&mut model, Message::CursorLast);

    assert_eq!(page_requests(&effects).len(), 1);
}

#[test]
fn moving_near_the_top_requests_nothing() {
    let mut model = long_partial_listing();

    let effects = update(&mut model, Message::CursorDown);

    assert!(page_requests(&effects).is_empty());
}

#[test]
fn the_next_page_is_requested_only_once() {
    let mut model = long_partial_listing();
    request_next_page(&mut model);

    let again = update(&mut model, Message::CursorUp);
    let and_again = update(&mut model, Message::CursorLast);

    assert!(page_requests(&again).is_empty());
    assert!(page_requests(&and_again).is_empty());
}

#[test]
fn a_complete_listing_never_requests_more() {
    let (mut model, _) = opened(|request| page_loaded(request, &numbered(0, 30)), 12);

    let effects = update(&mut model, Message::CursorLast);

    assert!(page_requests(&effects).is_empty());
}

#[test]
fn a_short_partial_page_requests_more_right_away() {
    let (_, effects) = opened(|request| partial_page(request, &numbered(0, 5)), 40);

    assert_eq!(page_requests(&effects).len(), 1);
}

#[test]
fn the_next_page_is_appended_and_the_cursor_keeps_its_entry() {
    let mut model = long_partial_listing();
    let request = request_next_page(&mut model);
    let cursor_before = model.cursor().map(|entry| entry.location.clone());

    update(
        &mut model,
        core(continuation_page(
            request,
            &numbered(FIRST_PAGE, 10),
            FIRST_PAGE,
            false,
        )),
    );

    assert_eq!(loaded_count(&model), FIRST_PAGE + 10);
    assert_eq!(
        model.cursor().map(|entry| entry.location.clone()),
        cursor_before
    );
}

#[test]
fn after_a_page_arrives_the_following_one_can_be_requested() {
    let mut model = long_partial_listing();
    let first = request_next_page(&mut model);
    update(
        &mut model,
        core(continuation_page(
            first,
            &numbered(FIRST_PAGE, FIRST_PAGE),
            FIRST_PAGE,
            true,
        )),
    );

    let second = request_next_page(&mut model);

    assert_ne!(first, second);
}

#[test]
fn a_duplicate_page_is_appended_once() {
    let mut model = long_partial_listing();
    let request = request_next_page(&mut model);
    let page = continuation_page(request, &numbered(FIRST_PAGE, 10), FIRST_PAGE, false);

    update(&mut model, core(page.clone()));
    update(&mut model, core(page));

    assert_eq!(loaded_count(&model), FIRST_PAGE + 10);
}

#[test]
fn a_page_for_another_request_is_ignored() {
    let mut model = long_partial_listing();
    request_next_page(&mut model);

    update(
        &mut model,
        core(continuation_page(
            RequestId::new(),
            &numbered(FIRST_PAGE, 10),
            FIRST_PAGE,
            false,
        )),
    );

    assert_eq!(loaded_count(&model), FIRST_PAGE);
}

#[test]
fn a_page_for_a_folder_already_left_is_ignored() {
    let mut model = long_partial_listing();
    let stale = request_next_page(&mut model);
    let next_folder = RequestId::new();
    model.pending = Some(next_folder);
    update(
        &mut model,
        core(page_loaded(next_folder, &[file("x"), file("y")])),
    );

    update(
        &mut model,
        core(continuation_page(
            stale,
            &numbered(FIRST_PAGE, 10),
            FIRST_PAGE,
            false,
        )),
    );

    assert_eq!(loaded_count(&model), 2);
}
