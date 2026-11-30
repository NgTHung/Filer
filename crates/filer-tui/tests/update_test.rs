mod support;

use std::time::Duration;

use filer_core::model::session::SessionId;
use filer_core::modules::navigation::navigator::NavState;
use filer_core::{Event, LocationRef, RequestId};
use filer_tui::model::{DirectoryListing, Effect, Message, Model, RunningState};
use filer_tui::update::update;

use support::{core, dir, file, page_loaded, request_error, uncorrelated_error};

fn waiting_for(request: RequestId) -> Model {
    Model {
        pending: Some(request),
        ..Model::default()
    }
}

fn loaded_names(model: &Model) -> Vec<&str> {
    match &model.listing {
        DirectoryListing::Loaded(listing) => listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect(),
        _ => Vec::new(),
    }
}

#[test]
fn quit_stops_the_app_without_effects() {
    let mut model = Model::default();

    let effects = update(&mut model, Message::Quit);

    assert!(effects.is_empty());
    assert_eq!(model.current_state, RunningState::Quit);
}

#[test]
fn the_awaited_page_replaces_the_listing() {
    let request = RequestId::new();
    let mut model = waiting_for(request);

    let effects = update(
        &mut model,
        core(page_loaded(request, &[dir("src"), file("a.txt")])),
    );

    assert!(effects.is_empty());
    assert_eq!(loaded_names(&model), ["src", "a.txt"]);
    assert_eq!(model.pending, None);
}

#[test]
fn a_page_for_another_request_is_ignored() {
    let request = RequestId::new();
    let mut model = waiting_for(request);

    update(
        &mut model,
        core(page_loaded(RequestId::new(), &[file("stale.txt")])),
    );

    assert!(matches!(model.listing, DirectoryListing::Loading));
    assert_eq!(model.pending, Some(request));
}

#[test]
fn an_error_for_the_first_load_becomes_the_screen() {
    let request = RequestId::new();
    let mut model = waiting_for(request);

    let effects = update(&mut model, core(request_error(request)));

    assert!(effects.is_empty());
    assert!(matches!(model.listing, DirectoryListing::Failed(_)));
    assert!(model.notices.current().is_none());
    assert_eq!(model.pending, None);
}

#[test]
fn an_error_after_a_listing_keeps_it_and_notifies() {
    let first = RequestId::new();
    let mut model = waiting_for(first);
    update(&mut model, core(page_loaded(first, &[file("a.txt")])));
    let second = RequestId::new();
    model.pending = Some(second);

    let effects = update(&mut model, core(request_error(second)));

    assert_eq!(loaded_names(&model), ["a.txt"]);
    assert!(model.notices.current().is_some());
    assert_eq!(effects.len(), 1);
}

#[test]
fn an_unrelated_error_does_not_fail_the_load() {
    let request = RequestId::new();
    let mut model = waiting_for(request);

    update(&mut model, core(request_error(RequestId::new())));
    update(&mut model, core(uncorrelated_error()));

    assert!(matches!(model.listing, DirectoryListing::Loading));
    assert_eq!(model.pending, Some(request));
}

#[test]
fn a_notice_schedules_its_own_expiry() {
    let mut model = Model::default();

    let effects = update(&mut model, core(uncorrelated_error()));

    let Some(notice) = model.notices.current() else {
        panic!("the error should be queued as a notice");
    };
    let [Effect::After(delay, Message::ExpireNotice(id))] = effects.as_slice() else {
        panic!("a notice should return exactly one expiry effect");
    };
    assert_eq!(*id, notice.id);
    assert!(*delay > Duration::ZERO);
}

#[test]
fn expiry_removes_only_its_own_notice() {
    let mut model = Model::default();
    update(&mut model, core(uncorrelated_error()));
    let first = model.notices.current().map(|n| n.id);
    update(&mut model, core(uncorrelated_error()));

    let Some(first) = first else {
        panic!("the first error should be queued");
    };
    update(&mut model, Message::ExpireNotice(first));
    let after_expiry = model.notices.current().map(|n| n.id);
    update(&mut model, Message::ExpireNotice(first));

    assert!(after_expiry.is_some_and(|id| id != first));
    assert_eq!(model.notices.current().map(|n| n.id), after_expiry);
}

#[test]
fn dismiss_removes_the_visible_notice() {
    let mut model = Model::default();
    update(&mut model, core(uncorrelated_error()));

    let effects = update(&mut model, Message::DismissNotice);

    assert!(effects.is_empty());
    assert!(model.notices.current().is_none());
}

#[test]
fn navigation_state_is_stored_as_core_reports_it() {
    let mut model = Model::default();
    let state = NavState {
        current: Some(LocationRef::local("/test")),
        can_up: true,
        ..NavState::default()
    };

    update(
        &mut model,
        core(Event::CurrentNavigateState {
            session: SessionId::new(),
            state,
        }),
    );

    assert!(model.nav.current.is_some());
    assert!(model.nav.can_up);
}

#[test]
fn resize_keeps_the_listing_and_returns_no_effects() {
    let request = RequestId::new();
    let mut model = waiting_for(request);
    update(&mut model, core(page_loaded(request, &[file("a.txt")])));

    let effects = update(
        &mut model,
        Message::Resize {
            width: 80,
            height: 24,
        },
    );

    assert!(effects.is_empty());
    assert_eq!(loaded_names(&model), ["a.txt"]);
}
