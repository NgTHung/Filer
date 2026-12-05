---
id: "REL-009"
title: "Scope read supersession to competing view requests"
status: In Progress
priority: "High"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "High"
tags: ["cancellation", "preview", "search", "navigation", "git", "bug", "ready-for-agent"]
whitepaper: "docs/adr/0001-core-runtime-lifecycle.md"
last_updated: 2026-12-05
---

## Summary

Apply ADR-0001 newest-intent behavior only to reads that replace the same view result. Scanner, previewer, and Git decorations each hold one `CancelMap` slot and one latest-request entry per Session, so any new read in a Session cancels the previous one and suppresses its result. Search keeps one slot per Session, which matches its single search view.

The terminal client design places the parent column, active column, and inspector in one Session, so these collisions occur on ordinary cursor movement. A probe on 2026-12-05 sent `ScanLocation` for `/a` and then `/b` in one Session through the scanner actor; `/b` loaded and `/a` produced no `DirectoryLoaded` and no `Error`. Previewer shares its slot across preview, metadata, and extended-metadata work. Git status for a second directory cancels the first directory's pending status.

A watched-folder change also collides with client work: the navigator starts a refresh under a Core-generated RequestId, and that refresh replaces a pending Navigate, which then receives neither a page nor an error.

Extract one read-slot module keyed by Session and view, and move scanner, previewer, and Git decorations onto it in separate reviewable commits. Land the failing public regression first. Terminal results for superseded reads belong to REL-016; paging chain ownership belongs to PIPELINE-012; Git watch subscriptions belong to MODULES-007.

## Acceptance Criteria

- [ ] New navigation, preview, or search intent supersedes prior work for the same purpose and view, with stale results rejected by correlation.
- [ ] Independent metadata loads and directory continuation requests do not cancel one another merely because they belong to the same Session.
- [ ] Explicit cancellation and Session closure still stop the intended read work without cancelling accepted mutations.
- [ ] Public-interface tests cover preview/metadata overlap, query replacement, valid continuation sequencing, late results, and cross-Session isolation using event barriers.
- [ ] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.

- [ ] First hold LoadMetadata behind a provider barrier and start LoadPreview in the same Session, then reverse the order; each independent metadata request completes without cancelling the preview.
- [ ] Two directory scans for different views in one Session both emit their results; a regression scanning `/a` then `/b` fails before the change.
- [ ] Hold a Navigate listing at a provider barrier, inject a watched-folder change, and observe FsChanged while the listing is held. After releasing the barrier, the client's Navigate receives its first page under the original RequestId before any replacement page for that view.
- [ ] Git status requests for different views in one Session both complete; a newer request for the same view still supersedes the older one.
- [ ] Read commands identify their view so one-view clients keep current behavior and a column client can name independent views; docs/core-api.md documents the identity and its default.
- [ ] Scanner, previewer, and Git decorations share one read-slot module instead of separate per-Session `CancelMap` and latest-request maps.
