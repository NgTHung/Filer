---
id: "TUI-004"
title: "Navigate between folders in the terminal"
status: "To Do"
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["tui:TUI-003", "core:NAV-003"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "api", "navigation", "testing", "enhancement", "ready-for-agent"]
last_updated: "2026-12-05"
---

## Summary

Browsing a folder tree requires moving between folders without losing your place. Use public core navigation commands and restore the cursor by Location when returning to a folder. Follow the [terminal design](../../docs/tui-design.md#browse-through-columns).

## Acceptance Criteria

- [ ] The terminal enters the folder under the cursor and supports parent, back, and forward navigation through public core commands. Core resolves locations and owns history.
- [ ] A new navigation supersedes the pending request and explicitly cancels obsolete listing work, including continuation work. Late pages and errors for superseded requests are ignored, and cancellation leaves the replacement request running.
- [ ] Returning to a folder restores its cursor by Location. If the remembered entry is gone, the cursor moves to a surviving neighbor or the empty state. Ordinary movement uses row indexes, and restoration matches Locations when the listing changes.
- [ ] Public-core integration tests cover rapid folder changes, return to a paged folder, late results, and recovery from permissions and disappearing targets. Synchronize on events or barriers and verify that focused crate checks and tests pass.
