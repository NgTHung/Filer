---
id: "TUI-003"
title: "Move through a loaded folder"
status: Done
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["tui:TUI-002"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "model", "performance", "enhancement", "ready-for-agent"]
last_updated: 2026-12-04
---

## Summary

A folder longer than the terminal is unusable until the user can move a cursor through it and the client loads more rows on demand. Add the cursor, scrolling, and continuation paging to the one-pane view. Following the [terminal design](../../docs/tui-design.md#update-state-before-rendering), the client model owns the cursor, scroll offset, and visible range; rendering only reads state and draws the visible rows in the [sparse layout](../../docs/tui-design.md#keep-the-layout-sparse).

## Acceptance Criteria

- [x] The model tracks the cursor row, the scroll offset, and the visible height; resize becomes a message, cursor movement keeps the cursor inside the visible range, and the cursor keeps its entry when continuation pages are appended. Matching the cursor by Location when rows are replaced belongs to [TUI-004](TUI-004-render-keyboard-browsing-with-ratatui-and-tachyonfx.md).
- [x] The view shows one path line, one entry per line with a trailing slash on folders, a single cursor highlight with a text marker as well as color, and one compact status line with key hints and loading or error state.
- [x] Names truncate by terminal display width, narrow terminals stay readable, and empty folders show an empty state.
- [x] Continuation pages are requested once, near the end of the loaded rows; duplicate and stale continuations are ignored, the client never sorts rows, and a partial listing is reported as partial instead of as a final total.
- [x] Update tests cover cursor movement, scrolling, resize, paging, and empty folders; test-backend checks cover layout, narrow widths, and Unicode names; focused crate checks and tests pass.

## Verification

`cargo test --locked -p filer-tui` passes 75 external tests and three doctests. The update tests cover cursor movement, scrolling, resize, and empty folders. The paging tests cover single requests, duplicate and stale responses, and cursor preservation on append. Ratatui's test backend checks the layout, partial counts, narrow widths, and Unicode names.

A Linux PTY run at 90 columns by 18 rows opened a 300-entry folder. The status showed `1/256+` on the first page and `256/300` after appending the second page with the cursor in the same place. Moving down changed the status to `257/300`. Quitting restored the terminal's main screen.

`cargo fmt --all --check`, `cargo check --locked -p filer-tui --lib`, and `cargo clippy --locked -p filer-tui --all-targets --no-deps -- -D warnings` pass.
