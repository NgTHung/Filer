# Arke and Filer performance comparison, 2026-11-30

File-manager timings can measure filesystem work, delivery to a client, or the
time until a user sees the result. This review maps Arke and Filer to those
boundaries so Filer maintainers can choose equivalent workloads and identify
which Windows techniques merit a test. It draws on source and published
measurements.

Arke is the closest open-source Windows desktop peer in this review. Its
headless directory services also provide a source-level comparison for
filer-core's local provider. Filer's public command and event API serves
clients that need request correlation, paging, and provider-backed locations.
Arke's public integration API serves automation of the running app.
[Arke core exports][arke-core] · [Arke integration contract][arke-api] ·
[Filer core API](../core-api.md)

## Revisions

Arke v0.10.3 shipped on 2026-11-29. The release tag resolves to
`31798fc3a993e90c336ddb731c1349cbdbf318eb`. The x64 portable binary
`arke-0.10.3.exe` hashes to
`sha256:e2a10748fb4884c4f845e4bcaf6b88f0ab66ec588903c853f82a04b2f56ed085`,
which matches the publisher's checksum. Filer references describe checkout
`7db6309f5ebbd3f5ffaff0e217c662f9a8675ea8`. [Arke release][release] ·
[Release checksum][checksum] · [Filer workspace](../../Cargo.toml)

## Product and engine boundaries

Arke ships an x64 and ARM64 Windows 10/11 desktop application. Its GPUI app
owns presentation and shell integration. The unpublished `arke-core`
library provides a path-based `Fs` trait, directory and search services, and
model and presentation primitives without a GPUI dependency. It also has
Windows-specific filesystem paths. The optional `arke-indexd` Windows service
ships inside the release executable. `arke-remote` routes SFTP, WebDAV and
Windows Portable Devices through `Fs`. Arke's local JSON integration API
exposes window and selection state, navigation and allowed palette commands.
The integration API excludes file mutations. [Workspace manifest][arke-workspace] ·
[Product platform][arke-platform] · [Core exports][arke-core] ·
[Core dependencies][arke-core-manifest] · [Index service][arke-indexd] ·
[Remote routing][arke-remote] ·
[Integration contract][arke-api]

Filer-core gives clients session- and request-correlated commands and events
for provider-backed locations, scanning, search, watches, previews and
mutations. The default assembly uses `LocalFs`. The scan code also has a
segmented archive path. The workspace includes the Linux terminal client. The
desktop track validates public core behavior in a minimal real window.
[Core API](../../crates/filer-core/src/api/handle.rs#L141) ·
[Segmented scan](../../crates/filer-core/src/modules/scan/execution/segmented.rs) ·
[Active scope](../task-tracking.md#agent-workflow)

## Directory reads and visible rows

Arke's `RealFs` tries `FindFirstFileExW` with `FindExInfoBasic` and
`FIND_FIRST_EX_LARGE_FETCH` on Windows. It builds rows with type, size,
timestamps and attributes from the find record. Long paths and unsupported
large fetches can fall back to `std::fs::read_dir`. Its stated reason for
larger fetches is fewer network round trips. [Filesystem adapter][arke-fs] ·
[Win32 enumeration][arke-winfs] · [Find record projection][arke-record]

Each Arke navigation starts a worker and assigns a generation, so an older
blocked network read can outlive navigation without returning stale rows to
the pane. `DirService` accumulates entries, sorts the final snapshot and can
clone and sort a partial snapshot at 200 ms intervals during slower reads.
Revisiting a cached network folder can show the old contents immediately.
GPUI's `uniform_list` renders the requested visible range of the resulting
model. Scrolling that model uses rows the listing already supplied. Large
resorts run on a background executor and check the listing version before
applying the result. [Directory service][arke-dir] · [Snapshot loop][arke-snapshot] ·
[Snapshot cadence][arke-cadence] · [Virtual list][arke-view] · [Resort][arke-resort]

Filer's local stream retains a `std::fs::ReadDir` between caller-requested
batches. It pulls each batch in one blocking task and selects type-only or
metadata detail. Provider-order pages can arrive before enumeration finishes.
Globally sorted or grouped pages inspect the whole input before producing a
correct first page, then serve later pages from a retained tail when the
retention budget permits. Arke's partial snapshots can change their leading
rows when later entries sort earlier. That difference matters when defining
the first correct viewport. [Local listing](../../crates/filer-core/src/vfs/local_listing.rs) ·
[Paging modes](../../crates/filer-core/src/pipeline/config.rs#L112) ·
[Ordered continuation](../../crates/filer-core/src/modules/scan/paging/ordered.rs)

Filer's historical local NTFS run isolates the same fetch flag Arke uses.
In the interleaved standalone test, the median
for 257 rows was 1.47–1.62 ms with `std::fs::ReadDir` and 2.69–2.89 ms with
`FIND_FIRST_EX_LARGE_FETCH`. At 10,000 rows, the ranges were 11.82–12.48 ms and
11.88–12.74 ms, respectively. An unflagged native prototype saved about
0.06 ms on Filer's metadata first page in the two quiet rounds, within the
observed run-to-run variation. The baseline kept `ReadDir` and covered local
NTFS on one machine. SMB with controlled round-trip latency is a distinct
test of Arke's rationale. [Filer Windows baseline](../../crates/filer-core/benches/baselines/2026-10-03-vfs-002-windows-i7-12700h-ntfs.md#native-enumeration) ·
[Arke fetch rationale][arke-winfs]

## Search work and index cost

Arke filters the current folder in its existing model. Recursive local search
walks breadth first and feeds a Nucleo matcher. Name edits can reuse the walked
items. Result snapshots carry up to 5,000 hits and the walk can stop at two
million examined items. Covered network folders can use an index in place of
the walk. Folder-scoped `content:` search reads matching candidates, including
supported PDF and Office formats. [Search modes][arke-search-doc] ·
[Recursive search][arke-walk] · [Network search path][arke-walk-net]

Arke's whole-computer name and metadata search queries a persisted index. It
deduplicates names, merges changes through an overlay, and can narrow a query
against previous matches as the user types. Builds normally walk eligible
roots in parallel. Where the optional service can list an NTFS volume, it
reads the MFT directly. USN journal replay maintains supported roots across
restarts. Other roots use directory walks and watches, and journal gaps can
trigger a rebuild. [Index layout and query][arke-index] ·
[Build fallback][arke-index-build] · [Index lifecycle][arke-index-service] ·
[MFT reader][arke-mft]

Filer's default search starts at one direct local location and walks breadth
first through `FsProvider::list`. It awaits a directory's listing before
matching its rows, even though browsing has a resumable listing stream. It
emits request-correlated match batches, with a default batch size of 50, and
checks cancellation and supersession. Its query model covers filename and
metadata filters. The search path has no persistent index. For a sparse query,
the first internal match can precede the first public result by the rest of
the walk. An early-match test can expose that delivery delay. [Filer search
dispatch and traversal](../../crates/filer-core/src/modules/search/searcher.rs#L94) ·
[Search queries](../../crates/filer-core/src/model/query.rs) ·
[Search scope](../../.tasks/core/SEARCH-002-specify-explicit-search-roots-with-stable-result-contracts.md)

## File operations

Arke provides copy, move, rename, batch rename, recycle, permanent deletion,
progress, cancellation and undo/redo for supported operations. The Windows
app uses `IFileOperation` for shell handling and conflicts, with specialized
copy, same-volume move and eligible local NTFS recycle paths. Its queue can
serialize jobs touching the same physical drive. Pausing the queue holds
waiting jobs while a running shell operation finishes. The recycle path can
move a folder into the Windows Recycle Bin as one item while preserving shell
restore. [Product operations][arke-ops-doc] · [Shell and fast paths][arke-ops] ·
[Drive queue][arke-queue] · [Recycle conditions][arke-recycle]

Filer-core exposes direct-local copy, move, delete or trash, rename, and
file and directory creation. Clients can observe progress and inspect or
resolve a session's operation queue. The conflict and undo types describe
provider guarantees and reversal metadata. Undo/redo and validated bulk
rename extend beyond the shipped command set. [Filer commands](../../crates/filer-core/src/api/commands.rs#L73) ·
[Operation contracts](../../crates/filer-core/src/model/operation.rs) ·
[Conflict and undo scope](../../.tasks/core/OPS-001-define-operation-conflict-and-undo-contracts.md) ·
[Bulk rename scope](../../.tasks/core/OPS-003-specify-validated-bulk-rename-as-the-first-advanced-operation.md)

## What the published timings measure

Arke's README reports about 0.7 s and a 128 MB memory figure to open a
generated 100,000-file folder from a cold process until the window settled,
against File Pilot 0.8.5 at 1.0–1.4 s and File Explorer at 2–3 s. It reports
about 10 s to build an index
of about four million items with the MFT service, against 21 s for Everything
1.4.1 Lite with its service and default size and date indexing. Its one-file
search places the target outside Windows Search's indexed folders when
comparing with Files 4.3 and File Explorer. Its one-take Recycle Bin demo
reports 0.2 s for Arke and 47.3 s for File Explorer, timed until the folder
left the list. These are the author's results on one Windows 11 PC with warm
filesystem caches and real-time antivirus active. [Published timings and method][arke-measured]

Arke's `--bench list` collects and sorts all rows headlessly, reports separate
enumeration and sort times, and fills the target to 100,000 items if needed.
Its generated mix includes directories and empty files. `--bench startup`
records the first app frame and a frame after the complete listing arrives.
`scroll` and `scroll-grid` record frame intervals and row build time during
scripted scrolling. `--bench index` builds into a fresh profile and reports
MFT or walk by volume, elapsed time and memory. It exits after building, so
query latency and journal catch-up require their own tests. Arke's CI script
compares its own base and head builds for headless listing and startup where
the window benchmark can run. [List mode][arke-list-bench] · [Window modes][arke-window-bench] ·
[Startup markers][arke-startup] · [Index mode][arke-index-bench] · [CI comparison][arke-perf]

Filer's isolated runner has one live implementation adapter for public-core
fast first page, 100k scale, metadata first page and continuation. Its first
row, viewport and page timestamps share the first page event. Examined-row
counts are unobservable through that adapter. Filer's separate native
benchmark records historical Linux and Windows runs. The comparative design
specifies the reference journey, primitive adapters, extended fixtures and
external adapters. This review adds no benchmark samples.
[Runnable benchmark package](../../crates/filer-core/benchmarks/README.md#adapters) ·
[Native benchmarks](../../crates/filer-core/benches/README.md) ·
[Comparative benchmark scope](../benchmarks/comparative-performance.md#implementation-boundary)

## Comparable workloads

| Boundary | Workload and peers |
| --- | --- |
| Directory engine | Compare `std::fs`, Tokio, Filer's local provider and an Arke `RealFs` adapter using the same flat-10k and flat-100k fixtures. Match row projection and record first row, 256-row page and complete membership. Arke's built-in headless mode is evidence for a full metadata read and sort. It cannot establish the protocol's fast, metadata-free case by dropping columns after collection. For the system peers, GIO exposes selectable attributes and cancellable async batches. KIO `KCoreDirLister` emits incremental `KFileItem` batches through completion and has a cache/reload switch. Record extra attributes, cache mode and any unavailable examined counts. [Filer protocol](../benchmarks/comparative-performance.md#benchmark-layers) · [Arke list mode][arke-list-bench] · [GIO attributes][gio-fields] · [GIO batching][gio-batches] · [KIO signals and reload][kio] |
| Sort and scroll | Check membership and order on the same complete snapshot before comparing sort time. Align collation and folders-first behavior. Measure Filer's continuation request latency through core events. Measure Arke scroll-to-target on a populated model at the application boundary. [Filer sort semantics](../adr/0002-default-name-order.md) · [Scenario barriers](../benchmarks/comparative-performance.md#version-1-barriers) · [Arke list rendering][arke-view] |
| Recursive search and indexing | Align roots, query semantics, hidden and ignore rules, link handling and result caps. Use early, deep, no-match and cancel cases. Verify complete membership below the caps, or compare an explicitly matched top-*k* result. Time first emitted match and quiescence as well as completion. Track index build, reload, warm query, and change-to-query visibility separately. Record whether each indexed root used MFT, a walk, or Windows Search and include service resource use. [Search cases](../benchmarks/comparative-performance.md#search) · [Recursive peers](../../.tasks/core/CORE-034-add-system-framework-and-recursive-peer-adapters.md) · [Arke index lifecycle][arke-index-service] · [Windows Search indexing][windows-search] |
| Terminal applications | Yazi is the browse peer and invokes `fd` for name search or `ripgrep` for content search. Pin those tools with Yazi if measuring search. Broot is the tree and interactive search peer. Its displayed tree can trim entries and its default search can stop early. Use `:total_search` for exhaustive search where the remaining semantics match. Validate terminal contents at fixed dimensions. [Yazi keys][yazi] · [Broot search and tree behavior][broot] · [External adapter task](../../.tasks/core/CORE-033-add-external-application-adapters-and-comparative-reports.md) |
| Windows applications | File Explorer and Filesmash are the tracked Windows GUI peers. Arke fits at that boundary. Match launch-to-first-correct-row and steady-state folder-switch milestones. Use Windows UI Automation for semantic rows and an observable frame marker for presentation timing. Separate a cold Arke process from a window opened by its resident instance. File Pilot, Files and Everything supply context for Arke's published tests. [Windows comparison task](../../.tasks/core/CORE-033-add-external-application-adapters-and-comparative-reports.md) · [Filesmash publisher][filesmash] · [Arke startup behavior][arke-main] · [Arke UI Automation][arke-uia] · [Microsoft UI Automation][uia] |
| Mutations and responsiveness | Compare recoverable recycle with recoverable recycle on identical fixtures. Check source disappearance, bin presence and successful restore. Time permanent delete and cross-volume copy or move as distinct workloads. Match overwrite decisions, verification and cancellation guarantees. Inject a focus or selection action during the job and report input-to-correct-frame latency separately from operation completion. [Responsiveness metrics](../benchmarks/comparative-performance.md#responsiveness-under-work) · [Arke recycle conditions][arke-recycle] |

Run Windows peers on one Windows and NTFS profile, and Linux peers on a
matched Linux profile. Pin binaries and settings, record process, filesystem
and semantic cache state for each sample, and use `not_supported` when a peer
cannot supply a required workload or observable phase. [Protocol and sampling](../benchmarks/comparative-performance.md#sampling-and-cache-policy) ·
[Windows peer criteria](../../.tasks/core/CORE-033-add-external-application-adapters-and-comparative-reports.md)

For a follow-up, the clearest experiment is an SMB run that varies
round-trip latency and compares first-page time with full enumeration time
for the two fetch modes. Local NTFS supports keeping Filer's existing
`ReadDir` path. The client experiment is to switch away from a slow directory
and measure how long the correct view takes to appear, then confirm that any
late results leave that view intact. An index experiment would measure build
cost and freshness alongside query latency. The project tracker records the
work order for the deferred adapters.
[Filer benchmark policy](../benchmarks/comparative-performance.md#sampling-and-cache-policy) ·
[Filer active scope](../task-tracking.md#agent-workflow)

[release]: https://github.com/Koimsurai/Arke/releases/tag/v0.10.3
[checksum]: https://github.com/Koimsurai/Arke/releases/download/v0.10.3/arke-0.10.3.exe.sha256
[arke-workspace]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/Cargo.toml#L1-L23
[arke-platform]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/README.md#building-from-source
[arke-core]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/lib.rs
[arke-core-manifest]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/Cargo.toml
[arke-indexd]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/indexd/src/lib.rs#L1-L6
[arke-remote]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/remote/src/lib.rs#L1-L7
[arke-api]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/docs/integration.md
[arke-fs]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/fs.rs#L230-L247
[arke-winfs]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/winfs.rs#L843-L899
[arke-record]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/winfs.rs#L1017-L1059
[arke-dir]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/service.rs#L1-L21
[arke-cadence]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/service.rs#L191-L198
[arke-snapshot]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/service.rs#L480-L586
[arke-view]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/explorer_view.rs#L1553-L1589
[arke-resort]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/explorer.rs#L2801-L2834
[arke-search-doc]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/README.md#search-syntax
[arke-walk]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/search.rs#L1-L47
[arke-walk-net]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/search.rs#L579-L615
[arke-index]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/index.rs#L1-L25
[arke-index-build]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/index.rs#L1051-L1079
[arke-index-service]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/index_service.rs#L1-L25
[arke-mft]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/indexd/src/mft.rs#L1-L20
[arke-ops-doc]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/README.md#L124-L134
[arke-ops]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/win_fileops.rs#L614-L725
[arke-queue]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/op_queue.rs#L1-L11
[arke-recycle]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/win_fast_recycle.rs#L1-L28
[arke-measured]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/README.md#performance
[arke-list-bench]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/bench_list.rs
[arke-window-bench]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/bench.rs
[arke-startup]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/explorer.rs#L4379-L4427
[arke-index-bench]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/bench_index.rs
[arke-perf]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/.github/perf/bench.ps1
[arke-main]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/main.rs#L1-L31
[arke-uia]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/README.md#accessibility
[gio-fields]: https://docs.gtk.org/gio/method.File.enumerate_children.html
[gio-batches]: https://docs.gtk.org/gio/method.FileEnumerator.next_files_async.html
[kio]: https://api.kde.org/kcoredirlister.html
[yazi]: https://yazi-rs.github.io/docs/quick-start/#keybindings
[broot]: https://dystroy.org/broot/documentation/usage/
[filesmash]: https://www.filesmash.app/download
[uia]: https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-uiautomationoverview
[windows-search]: https://learn.microsoft.com/en-us/windows/win32/search/-search-indexing-process-overview
