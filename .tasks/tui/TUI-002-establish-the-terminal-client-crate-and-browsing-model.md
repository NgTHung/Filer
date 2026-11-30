---
id: "TUI-002"
title: "Browse one folder through an embedded core"
status: Done
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["core:API-020", "core:REL-014"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "model", "testing", "enhancement", "ready-for-agent"]
last_updated: 2026-11-30
---

## Summary

Each later terminal feature needs a working path from a key press to core and back to the screen. Establish crates/filer-tui as the thinnest end-to-end client: one command opens a folder through one embedded FilerCore and one Session, and shows its first page. Model, update, and view follow the [terminal design's Elm split](../../docs/tui-design.md#update-state-before-rendering) from the start, so later slices extend each part instead of building them as separate layers. Write external tests in the crate tests directory before implementing transitions; avoid a shared client crate until the desktop or remote adapter demonstrates reusable behavior.

## Acceptance Criteria

- [x] One documented command opens a folder: the handshake binds the Session by Request identity, the default sorted pipeline is set before the first Navigate, and the first page replaces the loading state.
- [x] Model and update import neither Ratatui nor TachyonFX; update returns explicit effects, and every tracked core effect carries the RequestId that update records as pending.
- [x] Results for other requests are ignored, an error for the first load is shown in place of the list, and later or unrelated errors appear as expiring notices that keep the last usable view.
- [x] One bridge owns the core event receiver without competing clones; the loop redraws only after a message, and idle waits on input, core events, or effect deadlines.
- [x] Quit and failed runs restore the terminal, and core shutdown failures are reported without hiding the run's own error.
- [x] A library target lets tests compile without terminal initialization; external tests cover keymap, update, notices, startup, and test-backend rendering, and cargo fmt --check plus focused crate checks and tests pass.

## Verification

`cargo test --locked -p filer-tui` passes 32 external tests and one doctest. `startup_effects_load_a_sorted_first_page_from_core` drives handshake, the startup pipeline, and Navigate against a real embedded core and receives the sorted first page with dotfiles filtered. Update tests cover pending-request matching, stale pages, first-load failure, notices that keep the listing, expiry by id, and resize. View tests render loading, entries with a non-ASCII name, the failure message, and notices through Ratatui's test backend.

`cargo fmt --all --check`, `cargo check --locked -p filer-tui --lib`, and `cargo clippy --locked -p filer-tui --all-targets --no-deps -- -D warnings` pass. `model.rs` and `update.rs` import neither Ratatui nor TachyonFX.

A PTY run on Linux at 80x20 confirmed the alternate screen and cursor are restored after quit, after a permission-denied first load, and that a missing folder reports its error before raw mode starts. An unmapped key draws nothing, and a resize redraws. Shutdown error ordering in `main` is checked by reading the code, not by a test.

Clippy without `--no-deps` reports an existing `large_enum_variant` diagnostic in `crates/filer-core/src/api/event_sink.rs` at line 63.
