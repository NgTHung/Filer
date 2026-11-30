---
id: "TUI-002"
title: "Browse one folder through an embedded core"
status: "To Do"
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["core:API-020", "core:REL-014"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "model", "testing", "enhancement", "ready-for-agent"]
last_updated: "2026-11-30"
---

## Summary

Each later terminal feature needs a working path from a key press to core and back to the screen. Establish crates/filer-tui as the thinnest end-to-end client: one command opens a folder through one embedded FilerCore and one Session, and shows its first page. Model, update, and view follow the [terminal design's Elm split](../../docs/tui-design.md#update-state-before-rendering) from the start, so later slices extend each part instead of building them as separate layers. Write external tests in the crate tests directory before implementing transitions; avoid a shared client crate until the desktop or remote adapter demonstrates reusable behavior.

## Acceptance Criteria

- [ ] One documented command opens a folder: the handshake binds the Session by Request identity, the default sorted pipeline is set before the first Navigate, and the first page replaces the loading state.
- [ ] Model and update import neither Ratatui nor TachyonFX; update returns explicit effects, and every tracked core effect carries the RequestId that update records as pending.
- [ ] Results for other requests are ignored, an error for the first load is shown in place of the list, and later or unrelated errors appear as expiring notices that keep the last usable view.
- [ ] One bridge owns the core event receiver without competing clones; the loop redraws only after a message, and idle waits on input, core events, or effect deadlines.
- [ ] Quit and failed runs restore the terminal, and core shutdown failures are reported without hiding the run's own error.
- [ ] A library target lets tests compile without terminal initialization; external tests cover keymap, update, notices, startup, and test-backend rendering, and cargo fmt --check plus focused crate checks and tests pass.
