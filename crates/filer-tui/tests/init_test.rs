mod support;

use filer_core::LocationRef;
use filer_tui::model::{CoreEffect, DirectoryListing};
use filer_tui::update::{init, update};

use support::{core, core_effects, file, page_loaded};

#[test]
fn startup_sets_the_pipeline_before_navigating() {
    let (_, effects) = init(LocationRef::local("/test"));

    // The navigator scans with the pipeline it holds, so it must arrive first.
    assert_eq!(effects.len(), 2);
    assert!(matches!(
        core_effects(&effects).as_slice(),
        [CoreEffect::SetPipeline(_), CoreEffect::Navigate(..)]
    ));
}

#[test]
fn startup_waits_for_the_request_it_navigates_with() {
    let (model, effects) = init(LocationRef::local("/test"));

    let core = core_effects(&effects);
    let [_, CoreEffect::Navigate(_, request)] = core.as_slice() else {
        panic!("startup should navigate after setting the pipeline");
    };
    assert_eq!(model.pending, Some(*request));
}

#[test]
fn the_first_page_after_startup_is_shown() {
    let (mut model, _) = init(LocationRef::local("/test"));
    let Some(request) = model.pending else {
        panic!("startup must record the request it navigates with");
    };

    update(&mut model, core(page_loaded(request, &[file("a.txt")])));

    assert!(matches!(model.listing, DirectoryListing::Loaded { .. }));
}
