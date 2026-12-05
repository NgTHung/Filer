---
id: "REL-017"
title: "Count repeated watch subscriptions from one Session"
status: "To Do"
priority: "Low"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY"]
risk: "Low"
tags: ["watcher", "sessions", "bug", "ready-for-agent"]
last_updated: "2026-12-05"
---

## Summary

Watcher stores one subscription per Session and event mode for each Location, without a count. When two views in one Session watch the same directory, the first Unwatch stops change events for both. Count subscriptions per Session so the watch stays active until every subscriber releases it.

## Acceptance Criteria

- [ ] Two Watch commands for one Location from one Session followed by one Unwatch keep change events flowing; a second Unwatch stops them and releases the provider watch.
- [ ] UnwatchSession and Session closure release every counted subscription for the Session.
- [ ] Subscriptions from other Sessions are unaffected, covered by a cross-Session test.
- [ ] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.
