---
id: "NAV-003"
title: "Commit navigation state only after the target listing succeeds"
status: Done
priority: "High"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY"]
risk: "Medium"
tags: ["navigation", "state", "bug", "ready-for-agent"]
last_updated: 2026-12-14
---

## Summary

The navigator calls navigate_location, which replaces the current Location and pushes history, before the scanner lists the target. On 2026-12-05 a client opened folder A, navigated to a missing folder, and received PathNotFound, but Core kept the missing folder as current; Refresh failed again and Back was needed to reach A. NavigateUp from a one-component relative path such as tests resolves the parent to an empty path and lists it. Keep the previous Location and history until the target's first result arrives, and stop parent navigation at a root.

## Acceptance Criteria

- [x] A Navigate, Back, Forward, or NavigateUp whose listing fails leaves the current Location, history, and history index unchanged, and the client receives a correlated Error.
- [x] The navigation snapshot changes only when the target's first listing result arrives under the navigation's RequestId.
- [x] A superseded navigation never commits its target, even if its listing later succeeds. New navigation and initial Scan requests compete in submission order within a view.
- [x] NavigateUp from a root or from a one-component relative path returns a correlated Error without scanning an empty path.
- [x] Public-interface tests cover a missing target, a permission failure, refresh after failure, and parent navigation at roots, synchronized on events.
- [x] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.
- [x] A watch invalidation during navigation triggers a refresh only if the invalidated Location is current when navigation settles. A public-interface test uses the new listing's cursor after invalidating the previous Location.
