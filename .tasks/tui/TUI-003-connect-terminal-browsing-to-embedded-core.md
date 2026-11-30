---
id: "TUI-003"
title: "Move through a loaded folder"
status: In Progress
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["tui:TUI-002"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "model", "performance", "enhancement", "ready-for-agent"]
last_updated: 2026-11-30
---

## Summary

A folder longer than the terminal is unusable until the user can move a cursor through it and the client loads more rows on demand. Add the cursor, scrolling, and continuation paging to the one-pane view. Following the [terminal design](../../docs/tui-design.md#update-state-before-rendering), the client model owns the cursor, scroll offset, and visible range; rendering only reads state and draws the visible rows in the [sparse layout](../../docs/tui-design.md#keep-the-layout-sparse).

## Acceptance Criteria

- [ ] The model tracks the cursor row, the scroll offset, and the visible height; resize becomes a message, cursor movement keeps the cursor inside the visible range, and the cursor keeps its entry when continuation pages are appended. Matching the cursor by Location when rows are replaced belongs to [TUI-004](TUI-004-render-keyboard-browsing-with-ratatui-and-tachyonfx.md).
- [ ] The view shows one path line, one entry per line with a trailing slash on folders, a single cursor highlight with a text marker as well as color, and one compact status line with key hints and loading or error state.
- [ ] Names truncate by terminal display width, narrow terminals stay readable, and empty folders show an empty state.
- [ ] Continuation pages are requested once, near the end of the loaded rows; duplicate and stale continuations are ignored, the client never sorts rows, and a partial listing is reported as partial instead of as a final total.
- [ ] Update tests cover cursor movement, scrolling, resize, paging, and empty folders; test-backend checks cover layout, narrow widths, and Unicode names; focused crate checks and tests pass.
