---
id: "REL-016"
title: "Close superseded and cancelled reads with a correlated terminal result"
status: Done
priority: "High"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
depends_on: ["core:REL-009"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cancellation", "events", "bug", "ready-for-agent"]
whitepaper: "docs/adr/0001-core-runtime-lifecycle.md"
last_updated: 2026-12-14
---

## Summary

Clients need to distinguish a pending read from a cancelled or failed one. Give every accepted client scan, navigation listing, preview, metadata load, extended metadata load, search, and Git status request exactly one terminal result. A stalled stream or a worker panic must not leave a request pending. Core assigns its own IDs to watch refreshes, so cancellation of a refresh must not report an error for an unknown client request.

## Acceptance Criteria

- [x] Every accepted client scan, preview, metadata, extended-metadata, search, and Git status request ends with exactly one correlated terminal event: its result, an Error, or a Cancelled Error.
- [x] Superseded, explicitly cancelled, and Session-closed reads emit a Cancelled Error carrying their Request identity, and no result event follows it.
- [x] The terminal Cancelled event is emitted from the shared read-slot module rather than repeated in each actor.
- [x] Public-interface tests use provider barriers to cover supersession, explicit cancel, Session close, and a result that races cancellation.
- [x] A stalled listing open or batch read releases its provider future on supersession, explicit cancellation or Session closure. Its cancellation reaches the client before SessionDestroyed.
- [x] A read worker panic settles a pending request with a correlated ActorFailed error before SessionDestroyed and remains visible at shutdown. A committed result cannot be duplicated.
- [x] Cancelling an internal watch refresh emits no Cancelled error. Client requests retain their own results.
- [x] docs/core-api.md defines read acceptance, navigation and continuation results, progress, and watch cancellation alongside the terminal guarantee.
- [x] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.

## Evidence

The shared read slot chooses the terminal event once and retains it through event-queue backpressure. The Session waits for tracked read delivery before `SessionDestroyed`. The Core API reference describes the read and mutation guarantees together.

Provider barriers cover preview and navigation supersession, explicit scan cancellation, Session closure with active scan, metadata, extended metadata, search, and Git status reads, and a Git backend that returns success when cancelled. The scan closure test also verifies that the Session completes an accepted copy. A bounded event channel tests cancellation after a result commits, and a search timeout test checks for a single terminal error.

Provider barriers at `open_listing` and `next_batch` verify that replacement, explicit cancellation, and Session closure each drop the stalled call and yield one correlated cancellation. A manual refresh interrupts a watch refresh without surfacing a cancellation for the internal request ID.

A provider panic produces a correlated `ActorFailed` error and preserves the original failure at shutdown. Read-slot tests cover a panic after delivery, cleanup of the worker token, and refusal to start a read during Session closure.

`cargo fmt --check`, `cargo check --locked -p filer-core`, and `cargo test --locked -p filer-core` passed. The full suite passed 998 tests and ignored 21.
