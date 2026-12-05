---
id: "REL-009"
title: "Scope read supersession to competing view requests"
status: "To Do"
priority: "High"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "High"
tags: ["cancellation", "preview", "search", "navigation", "bug", "ready-for-agent"]
whitepaper: "docs/adr/0001-core-runtime-lifecycle.md"
last_updated: "2026-12-05"
---

## Summary

Apply ADR-0001 newest-intent behavior only to reads that replace the same view result. Previewer currently shares its per-Session cancellation slot across preview and metadata work. Inspect existing request classes and test the first interference regression before implementation. Separate request-lifecycle support from actor integration in reviewable stages; reuse current identities and avoid a new view model unless public behavior requires it.

The scanner also shares a single request slot per Session. With a pending Navigate on a watched folder, a filesystem change starts a refresh under a Core-generated RequestId. The refresh returns a page while the original Navigate gives the client neither a page nor a correlated terminal error. A separate paging failure occurs when opening a first page for directory B in the same Session invalidates a valid continuation for directory A.

## Acceptance Criteria

- [ ] New navigation, preview, or search intent supersedes prior work for the same purpose and view, with stale results rejected by correlation.
- [ ] Independent metadata loads and directory continuation requests do not cancel one another merely because they belong to the same Session.
- [ ] Explicit cancellation and Session closure still stop the intended read work without cancelling accepted mutations.
- [ ] Public-interface tests cover preview/metadata overlap, query replacement, valid continuation sequencing, late results, and cross-Session isolation using event barriers.
- [ ] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.

- [ ] First hold LoadMetadata behind a provider barrier and start LoadPreview in the same Session, then reverse the order; each independent metadata request completes without cancelling the preview.
- [ ] Hold a Navigate listing at a provider barrier, inject a watched-folder change, and observe FsChanged while the listing is held. After releasing the barrier, the client's Navigate receives its first page under the original RequestId before any replacement page for that view.
- [ ] With one Session, load a first page for directory A, then a first page for directory B. Continue A using its original cursor and verify its next rows arrive without restarting or losing B's cursor.
- [ ] Use existing purpose and Request identities for one-view clients; add multi-view identity only when public regression evidence requires it.
