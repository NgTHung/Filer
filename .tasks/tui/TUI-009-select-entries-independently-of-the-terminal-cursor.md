---
id: "TUI-009"
title: "Select entries independently of the terminal cursor"
status: "To Do"
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["tui:TUI-008"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY"]
risk: "Medium"
tags: ["cli", "model", "testing", "enhancement", "ready-for-agent"]
last_updated: "2026-12-04"
---

## Summary

Moving the cursor to inspect another entry must preserve the entries marked for later file operations. Track selected Locations independently of the cursor and draw a separate text marker.

## Acceptance Criteria

- [ ] A keyboard action toggles selection on the cursor entry. Moving the cursor leaves selection intact, and a selected row stays distinguishable whether or not it carries the cursor.
- [ ] Selected Locations that still appear after a same-folder refresh stay selected even when their row indexes change.
- [ ] State and Ratatui test-backend tests cover toggling, movement, separate markers, and same-folder refresh. Focused crate checks and tests pass.
