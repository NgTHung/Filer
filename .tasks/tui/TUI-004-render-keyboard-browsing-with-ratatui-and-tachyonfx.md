---
id: "TUI-004"
title: "Navigate between folders and change the listing"
status: "To Do"
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["tui:TUI-003"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "api", "navigation", "testing", "enhancement", "ready-for-agent"]
last_updated: "2026-11-30"
---

## Summary

Browsing means moving between folders and shaping what each one shows, while core stays the authority for navigation, order, and filtering. Drive entering, parent, history, refresh, sorting, and hidden-file control through public core commands. Keep the user's place across navigation and refresh by Location, as the [terminal design](../../docs/tui-design.md#browse-through-columns) requires, and keep the cursor separate from the selection used by later file operations.

## Acceptance Criteria

- [ ] Enter, parent, back, forward, refresh, sorting, and hidden-file control send public Navigate, history, Refresh, and pipeline commands; all filesystem behavior stays behind core.
- [ ] A new navigation replaces the pending request, late results cannot replace the current folder, and explicit read cancellation stops obsolete listing work.
- [ ] Returning to a folder and refreshing it restore the cursor by Location; when the entry disappears the cursor moves to a surviving neighbor or the empty state. Movement keeps using the row index, so the Location lookup runs only when rows are replaced, not on every key press.
- [ ] Selected Locations are separate from the cursor, use their own marker, and survive a same-folder refresh.
- [ ] Watch-driven external changes refresh the current folder, and the bridge keeps receiving during loading, error recovery, and read-only shutdown.
- [ ] Public-core integration tests cover rapid folder changes, continuation, external refresh, permission and disappearing-file errors, and late results with barriers rather than sleeps; focused crate checks and tests pass.
