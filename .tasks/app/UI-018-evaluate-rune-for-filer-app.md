---
id: "UI-018"
title: "Evaluate Rune for filer-app"
status: "To Do"
priority: "Low"
type: "Epic"
parent: "UI-001"
depends_on: ["UI-002"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK", "PIPELINE-TRANSFORMS"]
risk: "High"
impact: "Tests whether Rune can meet the desktop contract with an isolated dependency stack."
tags: ["testing", "benchmark", "performance", "dependencies", "portability"]
whitepaper: "docs/architecture/filer-app.md"
last_updated: "2026-12-03"
---

## Summary

Evaluate [Rune](https://github.com/anomalyco/rune) through the shared lab. Use an isolated prototype workspace so Rune’s required Cargo patches stay out of the production workspace.

## Exit Criteria

- [ ] A release build pinned to a Rune revision opens a window on the supported desktop targets, or the report records a reproducible build or platform blocker and identifies the scenarios it prevents.
- [ ] The adapter completes the shared million-entry workload with row construction and layout limited to the visible range plus overscan, or measurements identify the virtualization blocker.
- [ ] Headless scripts assert the shared interaction results. Native window tests cover event-loop wakeups, OS accessibility, IME, clipboard, and multi-item drag-and-drop on supported targets. The report identifies any scenario a reproduced blocker prevents.
- [ ] The report records release-build measurements for every reachable scenario, the Rune and renderer revisions, adapter size, required dependency patches, missing capabilities, and the cost of updating and packaging the pinned stack.
