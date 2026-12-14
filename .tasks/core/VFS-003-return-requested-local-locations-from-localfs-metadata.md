---
id: "VFS-003"
title: "Return requested local locations from LocalFs metadata"
status: Done
priority: "High"
type: "Bug"
milestone: "0.3.1"
risk: "Medium"
impact: "One local file can carry two identities, so selection, cache, and decoration lookups keyed by location can miss on macOS and through symlinked folders."
tags: ["bug", "vfs", "location", "portability", "ready-for-agent"]
last_updated: 2026-12-14
---

## Summary

Clients use Locations to match metadata with directory rows. Canonicalization caused those Locations to diverge when a path crossed a symlinked directory, such as `/var` on macOS. On Windows, canonicalization can also add a verbatim prefix and expand 8.3 short names. `LocalFs::metadata` uses the requested path after expanding a leading `~`, so its Location matches the listing. [macOS failure](https://github.com/NgTHung/Filer/actions/runs/36819277073) · [Windows failure](https://github.com/NgTHung/Filer/actions/runs/36820018191)

## Acceptance Criteria

- [x] LocalFs::metadata and LocalFs listings report the same location for one entry reached through a symlinked ancestor, with a test that runs on every platform.
- [x] Home-relative expansion in NodeEntry::from_path keeps working, with a test.
- [x] The macOS and Windows ignore on test_local_fs_metadata is removed and it passes in CI on Linux, Windows, and macOS.
- [x] Metadata for `.` and paths ending in `..` uses the resolved directory name for display and Unix hidden status while preserving the requested Location. Tests cover both forms.

## Verification

The linked-directory regression reproduced the mismatch on Linux before the fix. It uses a symlink on Unix and a junction on Windows. The home-expansion test supplies `HOME` in a subprocess to isolate its environment from other tests.

The initial Linux, macOS, and Windows CI test steps passed on a validation branch based on `origin/main` with the VFS-003 changes applied. That run allowed the existing `large_enum_variant` lint in its test matrix. The separate feature checker ran strict Clippy and reported failures in its minimal and default configurations. Both configurations passed their test phases. [Initial CI run](https://github.com/NgTHung/Filer/actions/runs/49316071900)

The review regression test looks up `.` and `child/..` from a directory named `.hidden` and checks the Location, name, and Unix hidden flag. The local workspace tests passed with all features and `filer-app` excluded. Focused local provider and node entry tests passed in CI on Linux, macOS, and Windows. [Follow-up CI run](https://github.com/NgTHung/Filer/actions/runs/49320442186)
