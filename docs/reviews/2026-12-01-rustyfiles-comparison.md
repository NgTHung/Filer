# RustyFiles, Arke and Filer performance comparison, 2026-12-01

File-manager speed tests can hide which work made a folder appear or a
transfer finish. This follow-up helps Filer maintainers choose measurements
that isolate enumeration, delivery, presentation and recovery. RustyFiles
adds useful references for watched directories, parallel transfers and
archive decoding. [Arke comparison](2026-11-30-arke-comparison.md) ·
[Filer benchmark protocol](../benchmarks/comparative-performance.md)

RustyFiles belongs alongside Arke as a Windows desktop peer. Its macOS beta
adds a desktop reference on a second platform. Its strongest references for
`filer-core` are interrupted transfer recovery and archive decoding. The
published `rarchive` crate provides a standalone decoder to benchmark.
Filer's shared command and event API and demand-driven listing cursor serve
both terminal and desktop clients. [RustyFiles release][release] ·
[Transfer recovery][copy-resume] · [Archive reader][rarchive-registry] ·
[Filer Core API](../core-api.md#directory-loading)

The source review pins RustyFiles v1.0.6, released November 30, to
`d53c881017a2e87935a4431e166b43902ecc546e`, Arke v0.10.3 to
`31798fc3a993e90c336ddb731c1349cbdbf318eb`, and the Filer checkout to
`3bce7d7b2d51b530eccad595c09feea6757f2469`. All timings below come from
the publishers. [RustyFiles release][release] · [RustyFiles workspace][workspace] ·
[Arke comparison](2026-11-30-arke-comparison.md#revisions)

## What the two apps share

Windows 11 x64 and ARM64 get the GPUI desktop app, DirectLook, Explorer
integration and the Windows search and transfer engines. The macOS 26 beta
runs on Apple silicon and Intel and uses AppKit, system Quick Look and the
`rf-mac` UniFFI bridge in its own workspace. Both apps offer tabs, split
panes, archive browsing, bulk rename, Git status and Ferry. The Mac uses
Foundation file operations and mounts server shares through NetFS. The
Windows Dock, desktop and HyperSearch belong to the Windows app. [Platform
support][platform] · [Mac bridge][mac-manifest] · [Mac file operations][mac-copy] ·
[Mac server mounts][mac-net]

`rf-core` is an app-internal, UI-independent Rust library with no GPUI or
AppKit dependency. It supplies entries, tab locations and history, sorting,
name filtering and other shared logic such as rename and transfer planning
helpers. Windows recursive search and the name index live in `rf-win`.
Windows routes local paths, FTP, share roots, shell locations and archives
in the app. Archive paths split into a container file and an inner path.
The Mac bridge calls the shared `rf-archive` crate. Windows Git runs the
user's Git from `rf-win`, and the Mac runs `/usr/bin/git` from Swift.
[Core exports][core] · [Core manifest][core-manifest] ·
[Tab locations][location] · [Windows routing][routing] · [Archive paths][archive-view] ·
[Mac archive bridge][mac-archive] · [Windows Git][git-win] · [Mac Git][git-mac]

The workspace marks `rf-core` and `rf-archive` unpublished. The UniFFI
binding serves the Swift app, and the Windows search pipe explicitly
serves the Dock. These are internal interfaces. Arke offers a headless
path-based `Fs` interface and a separate documented integration API for the
running app. Filer's public Core API is the client contract for
provider-aware Locations and Session- and Request-correlated events. Its
Git integration produces client-neutral file decorations.
[Workspace publication settings][workspace] · [Dock search pipe][pipe] ·
[Arke core][arke-core] · [Arke integration API][arke-api] ·
[Filer Core API](../core-api.md) ·
[Filer Git decorations](../../crates/filer-core/src/modules/git_decorations/mod.rs)

## Directory listing and scrolling

| Implementation | When rows become available |
| --- | --- |
| RustyFiles on Windows | A worker runs `FindFirstFileExW` with `FindExInfoBasic` and `FIND_FIRST_EX_LARGE_FETCH`. It projects metadata from the find record and pushes 512-row batches for normal browsing, then sends the completed view order. GPUI coalesces available messages and rejects stale generations. It rebuilds the visible order on arrival through 20,000 entries or when grouped. Larger ungrouped loads can append in arrival order until the final sort. The virtual list renders ranges from that growing model. [Win32 listing][listing] · [Row metadata][find-row] · [Producer and UI update][win-batch] · [Virtual rows][virtual] |
| RustyFiles on macOS | A detached task calls `Folder::open`. Rust collects names with `read_dir`, runs per-entry metadata lookups in parallel, filters and sorts row indices, then returns a complete folder. AppKit checks the load ID before installing it. Row-by-row FFI access serves that in-memory snapshot. [Mac enumeration][mac-list] · [Mac folder API][mac-folder] · [Mac sort][mac-sort] · [Mac load and commit][mac-load] |
| Arke on Windows | The worker pushes a full sorted snapshot and can push partially sorted snapshots every 200 ms during a slow listing. The top rows of a partial snapshot may change. Virtual scrolling consumes the model the worker loaded. [Arke directory service][arke-dir] · [Arke comparison](2026-11-30-arke-comparison.md#directory-reads-and-visible-rows) |
| Filer Core | The client supplies a Directory cursor for each continuation. In provider order, the local stream retains `ReadDir` and pulls rows on demand with fast or metadata detail. Global sort or grouping first examines the full input, then serves pages from a retained tail within budget or rewalks at the sort boundary. [Local listing](../../crates/filer-core/src/vfs/local_listing.rs) · [Paging modes](../../crates/filer-core/src/pipeline/config.rs#L112) · [Ordered continuation](../../crates/filer-core/src/modules/scan/paging/ordered.rs) |

RustyFiles and Arke use the same Win32 large-fetch flag. Filer's local NTFS
baseline measured higher first-page latency with that flag. Keep first-page
and full-enumeration measurements distinct when testing it over SMB.
[RustyFiles enumeration][listing] ·
[Filer NTFS baseline](../../crates/filer-core/benches/baselines/2026-10-03-vfs-002-windows-i7-12700h-ntfs.md#native-enumeration) ·
[Arke fetch rationale](2026-11-30-arke-comparison.md#directory-reads-and-visible-rows)

For live updates, RustyFiles v1.0.6 can stat changed names off the UI
thread and patch the Windows listing, with a full reload path when the
watcher requests a rescan. The README's rename-storm figures describe
periodic full rereads. A matched test should check selection identity,
watch-to-correct-view latency and input-to-frame latency during both small
patches and a forced rescan. [Watch dispatch][watch] · [Patch and reload][watch-apply] ·
[Published live test][live-numbers]

## Search and index cost

RustyFiles on Windows builds a persisted name index by walking fixed NTFS
or ReFS volumes. HDDs are opt-in and walked by one low-priority thread
after the PC is idle. The build normally enumerates file IDs in 64 KiB
directory batches and can fall back to enumeration without IDs. Entries
use parallel arrays for parent ID, interned name ID and flags, nine bytes
per entry before name and lookup tables. Querying matches distinct names,
then checks entry and ancestor flags and reconstructs paths. The regular
folder search gives the in-house index, Windows Search and walk separate
50,000-hit budgets.
The app can stat indexed hits to build visible rows and ask Windows Search
for content and AQS when it covers the folder. [Index layout][index] ·
[Build enumeration][index-list] · [Index worker policy][index-threads] ·
[Roots and maintenance][index-follow] · [Query and UI routing][search-route]

The Windows index skips reparse-point descent, named caches such as
`node_modules` and `.git`, the Windows directory and user exclusions. A
query rooted inside an excluded subtree can fall back to a disk walk.
The persisted index stores a USN position and directory IDs. The
unprivileged journal reports changed parent IDs, so the app relists those
directories at startup and during live polling where the journal is
available. Other volumes use watches for live refresh. Journal loss or
more than 200,000 changed parent IDs can trigger a new walk. Arke can read
the NTFS MFT directly for a cold build through its optional service and
replay USN changes. It also supports a walk-based build and indexes
metadata.
[Exclusions and traversal][index-exclusions] · [Query coverage][index-query] ·
[Unprivileged USN][usn] · [Refresh cutoff][index-catchup] ·
[Watch setup][index-watch] · [Roots and maintenance][index-follow] · [Arke index build][arke-build] ·
[Arke index lifecycle][arke-index]

The Mac uses a cancellable parallel name walk with polled batches. It
skips package descent, directory symlinks and nested mounts. Its
50,000-hit check gates the pending buffer before appending a folder's
batch, so a pollable search can return more than 50,000 hits in total.
Arke's separate recursive walk uses Nucleo and caps result snapshots at
5,000 hits and the walk at two million examined entries. Filer's local
search walks breadth first and waits for each directory's listing before
matching, with a default 50-hit event batch and no persistent index.
[Mac search job][mac-search] · [Mac polling loop][mac-poll] · [Arke recursive search][arke-walk] ·
[Filer search loop](../../crates/filer-core/src/modules/search/searcher.rs#L145)

## Transfers and recovery

Both Windows peers schedule large files first and rotate small jobs across
destination folders to reduce contention, using `CopyFile2` for eligible
files. RustyFiles chooses two workers for seek-penalty disks, four for
removable or unknown storage, and 4–16 otherwise. It handles replace,
skip and keep-both, plus pause and throttling. Replacements copy beside the
destination before rename, and shell fallback handles ineligible work.
Arke's fast path uses up to eight workers for preflighted, conflict-free
local copies, and delegates other cases to `IFileOperation`. Its queue
can serialize jobs by physical drive. Filer uses a per-Session mutation
queue, identity-aware preflight and sequential provider copy calls.
Its cross-volume move fallback removes the source after the provider
copy succeeds, without a separate readback check.
[RustyFiles job ordering][copy-order] · [Copy and replacement][copy-write] ·
[Transfer routing and verification][copy-finish] · [Worker count][copy-workers] ·
[Arke copy engine][arke-copy] · [Arke drive queue][arke-queue] ·
[Filer preflight](../../crates/filer-core/src/vfs/local_transfer.rs) ·
[Filer transfer](../../crates/filer-core/src/modules/operations/transfer.rs) ·
[Filer mutation queue](../../crates/filer-core/src/modules/operations/queue.rs)

RustyFiles syncs the original transfer plan and records completed items in
a checksummed journal with periodic syncs. Interrupted jobs can resume
completed-file progress and use Windows restartable copy for files of at
least 2 GiB. Journal setup can fail and let a copy proceed. Successful
writes are recorded before the separate verification phase, and a handled
failure or cancellation closes the journal. This is process-interruption
recovery. Filer's recovery path holds the queue slot for a live Session's
decision. RustyFiles' optional quick check compares size and modification
time. Full verification also compares bytes with an unbuffered destination
read. The fast cross-volume move checks copied files before removing their
sources, using at least the quick mode. Coverage differs for shell
fallback. [Journal writer][journal] · [Plan and completion records][copy-journal] ·
[Restart threshold][copy-threshold] · [Resume][copy-resume] ·
[Verification][copy-check] · [Transfer completion][copy-finish] ·
[Filer recovery](../../crates/filer-core/src/modules/operations/recovery.rs)

## Archives

RustyFiles shares `rf-archive` across both apps for browsing and extraction
of ZIP, 7z, RAR, tar variants and ISO/UDF. It creates ZIP, 7z and tar
variants and edits eligible ZIP, 7z and tar archives. RAR creation calls
an installed WinRAR or RARLAB `rar`. Windows caches archive listings by
container path and modification time, then projects immediate children.
The Mac builds a reusable archive object for child folders. [Archive
formats and dependencies][archive-manifest] · [Read and extract routing][archive-extract] ·
[Edit eligibility][archive-edit] · [RAR writer][winrar] ·
[Windows archive cache][archive-view] · [Mac archive bridge][mac-archive]

The separately published `rarchive` reader handles RAR and preferred ZIP
and 7z paths, with `zip` and `sevenz-rust2` fallbacks in `rf-archive`.
The Windows lockfile pins `rarchive` 0.1.0 and the Mac pins 0.1.1. The
reader schedules independent members or decodable RAR 5 and LZMA2 blocks
in parallel and exposes a sink for decoded bytes, with a worker memory
budget and priority control. Third-party `rars` generated some RAR
benchmark fixtures.
Arke has its own parallel ZIP extraction path, uses `sevenz-rust2` for
7z and uses Windows libarchive or `tar.exe` for RAR and some compressed
tar formats. Filer's Provider-backed ZIP browsing projects directory rows
from the central directory. The segmented resolver supports one archive
boundary and the ZIP provider leaves member reads unimplemented. Filer's
archive metadata supports more formats, including opt-in RAR via `unrar`.
[Crate registry][rarchive-registry] · [Reader 0.1.0][rarchive-win] · [Reader 0.1.1][rarchive-mac] ·
[Windows lock][lock-win] · [Mac lock][lock-mac] · [Read and extract routing][archive-extract] ·
[RAR measurements][rar-numbers] · [rars project][rars] · [Arke archives][arke-archive] ·
[Arke parallel ZIP][arke-zip] · [Filer ZIP provider](../../crates/filer-core/src/vfs/archive.rs) ·
[Filer segmented resolver](../../crates/filer-core/src/vfs/segmented.rs) ·
[Filer archive metadata](../../crates/filer-core/src/services/metadata/extractors/archive.rs)

## What the speed tests time

| Test | Measurement boundary |
| --- | --- |
| Windows folder open | Time starts before process spawn. The harness finds a new window by folder title, sizes it to 1200 × 800 and polls a sampled `PrintWindow` pixel hash after 25 ms sleeps. It reports the last change once the hash stays quiet for 500 ms. A warm-up precedes three measured runs. A matching title and quiet pixels provide no proof of correct rows, complete membership or a presented first viewport. A resident window process is marked shared, and its memory figure covers the whole process. [Capture loop][win-bench] · [Sampling][win-runs] |
| macOS folder listing | Three in-process calls per side on generated 1k, 10k and 100k folders. It times `Folder.open` against Foundation directory enumeration, resource-value lookups and localized name sorting. Rust runs first, and both retain different row data. It measures a whole-folder primitive against Foundation, with no Finder process, window or render timing. [Mac speed test][mac-bench] |
| Windows copy, unzip and search | The app times in-process engine returns into fresh destinations. Copy uses a default tracker with verification off. The baseline is quiet shell copy. ZIP compares `rf-archive` extraction to shell copy out of Explorer's compressed-folder namespace. It attempts two runs and stops after a round with a side above eight seconds. Search times the walk to completion with a discard callback. The separate search example measures index build and vector-return query, plus first emitted batch and completion for the walk and Windows Search. The README-linked `copybench` uses a different, RustyFiles-only fixture of 20,000 small files and twenty 50 MiB files, with optional journaling. [Engine measurements][engine-bench] · [Run policy][engine-runs] · [Shell copy][shell-copy] · [Copy example][copy-example] · [Search example][search-example] |
| RAR decoding | The 1.3 GB result of 0.28 s versus 2.79 s for UnRAR comes from warm-cache decoding into memory with CRC checks, best of three at high priority. The same fixture took 0.98 s with one RustyFiles reader thread. The 400 MB solid case took 0.21 s with either reader mode. These isolate decoder and parallelism costs. Disk extraction has a separate workload. [Decoder measurements and method][rar-numbers] |

RustyFiles' README reports 281 ms versus 2,318 ms for 100,000 files and
1.8 s versus 25.6 s for 10,000 small copies on a Ryzen 7 9800X3D,
NVMe and Windows 11 with v0.8.6 on November 16. The resident-window
numbers come from an earlier November 6 build. The indexed `rapor` search
is from v0.4, and the `*.dll` example is a warm disk walk with different
junction membership from the shell commands. In v1.0.6 the walk selects
four to eight below-normal-priority workers. The reported 0.2 s journal
catch-up and 30 s walk measure different index phases on the same root.
Arke's README puts its 100k window open at about 0.7 s on an Intel
i9-13900 and Samsung 990 PRO. Filer's historical local NTFS enumeration
baseline uses an i7-12700H. The different builds, machines and stopping
conditions prevent an overall speed ranking. RustyFiles does include an
ignored test for cold and resident RustyFiles and Arke windows on one
machine. [RustyFiles published results][numbers] · [Walk workers][walk-workers] ·
[Arke results][arke-numbers] · [Filer NTFS baseline](../../crates/filer-core/benches/baselines/2026-10-03-vfs-002-windows-i7-12700h-ntfs.md) ·
[Same-machine comparison harness][arke-harness]

The Windows `list_bench` example compares recursive Win32 enumeration
calls at several buffer sizes. It measures a complete walk. Arke's
headless list mode measures one directory and reports enumeration and
sort separately. Both can inform primitive tests alongside Filer's public
Directory page timings. [RustyFiles enumeration example][list-example] ·
[Arke benchmarks](2026-11-30-arke-comparison.md#what-the-published-timings-measure)

## Experiment order for Filer

1. Run the existing flat-10k and flat-100k Core cases first. Match row
   projection and collation. Time the first correct viewport, full
   snapshot and next requested page separately. For a Windows desktop
   run, put RustyFiles, Arke and Explorer on one host, separate cold
   processes from resident windows, and check semantic rows as well as
   frames. Add a slow SMB switch-away case and a watched rename case.
   Compare platform primitives separately with `std::fs`, Tokio, GIO
   attribute batches, KIO incremental listing and macOS Foundation where
   applicable. Use Yazi for the terminal browse journey. [Filer benchmark
   layers](../benchmarks/comparative-performance.md#benchmark-layers) ·
   [Peer roles and cache conditions](2026-11-30-arke-comparison.md#comparable-workloads)
2. Test transfer correctness before tuning concurrency. Use one directory
   versus 100 destination directories, a large-file control and matched
   native and shell copy paths. Time planning, copy, verification and
   recovery separately. Interrupt before replacement and before source
   removal, then check source and destination bytes after restart. Track
   input latency while the workers run. [RustyFiles copy and recovery][copy-resume] ·
   [Filer responsiveness cases](../benchmarks/comparative-performance.md#responsiveness-under-work)
3. Measure early, deep and absent search hits with matched roots, hidden
   rules, link handling, query and result caps. Use Broot's exhaustive
   mode where the semantics match, and pin `fd` or `ripgrep` with Yazi
   when comparing its search shortcuts. If warm repeated queries justify
   an index, use RustyFiles for an unprivileged walk plus journal,
   Arke and Everything for NTFS MFT builds, and Windows Search for covered
   roots. Record build, reload, query and change-to-result time separately.
   [Filer search cases](../benchmarks/comparative-performance.md#search) ·
   [Peer roles](2026-11-30-arke-comparison.md#comparable-workloads)
4. Evaluate `rarchive` when archive member reads or extraction enter
   scope. Compare ZIP listing and selected-member reads through the
   Provider, then separate decode-to-sink from writes to a real
   destination. Include independent and solid streams, encrypted or
   split archives, and measure both output integrity and memory.
   [Reader contract][rarchive-win] ·
   [Filer archive provider](../../crates/filer-core/src/vfs/archive.rs)

[release]: https://github.com/gelenmedya/rustyfiles/releases/tag/v1.0.6
[platform]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/README.md#macos-beta
[workspace]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/Cargo.toml#L1-L17
[core]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-core/src/lib.rs#L1-L26
[core-manifest]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-core/Cargo.toml
[location]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-core/src/history.rs#L1-L36
[mac-manifest]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-mac/Cargo.toml#L1-L27
[mac-copy]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/macos/Sources/RustyFiles/FileOps.swift#L8-L69
[mac-net]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/macos/Sources/RustyFiles/ConnectServer.swift#L1-L60
[mac-archive]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-mac/src/archive.rs#L42-L163
[routing]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/folder_view.rs#L1850-L2072
[archive-view]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/archive_view.rs#L224-L294
[git-win]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/git.rs#L105-L176
[git-mac]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/macos/Sources/RustyFiles/GitBar.swift#L1-L69
[pipe]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/search_pipe.rs#L1-L20
[listing]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/listing.rs#L37-L124
[find-row]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/listing.rs#L161-L181
[win-batch]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/folder_view.rs#L2243-L2370
[virtual]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/folder_view.rs#L5972-L5981
[mac-list]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-mac/src/lib.rs#L424-L461
[mac-folder]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-mac/src/lib.rs#L109-L195
[mac-sort]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-mac/src/lib.rs#L205-L228
[mac-load]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/macos/Sources/RustyFiles/BrowserWindowController.swift#L835-L895
[watch]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/folder_view.rs#L1774-L1829
[watch-apply]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/folder_view.rs#L2436-L2525
[live-numbers]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/README.md#a-100000-file-folder-that-keeps-changing
[index]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/nameindex.rs#L1-L28
[index-list]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/nameindex.rs#L291-L314
[index-threads]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/nameindex.rs#L566-L580
[index-follow]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/indexer.rs#L337-L392
[index-watch]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/indexer.rs#L99-L156
[index-exclusions]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/nameindex.rs#L487-L563
[index-query]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/nameindex.rs#L762-L816
[index-catchup]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/nameindex.rs#L1058-L1071
[usn]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/usn.rs#L1-L8
[search-route]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/folder_view.rs#L2090-L2240
[mac-search]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-mac/src/search.rs#L11-L132
[mac-poll]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/macos/Sources/RustyFiles/BrowserWindowController.swift#L910-L957
[copy-order]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/fastcopy.rs#L371-L396
[copy-write]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/fastcopy.rs#L482-L620
[copy-finish]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/fastcopy.rs#L751-L855
[copy-workers]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/fastcopy.rs#L1249-L1270
[copy-threshold]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/fastcopy.rs#L45-L66
[copy-journal]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/fastcopy.rs#L870-L956
[copy-resume]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/fastcopy.rs#L1028-L1115
[copy-check]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/fastcopy.rs#L1138-L1229
[journal]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/journal.rs#L1-L74
[archive-manifest]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-archive/Cargo.toml
[archive-extract]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-archive/src/lib.rs#L924-L1027
[archive-edit]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-archive/src/edit.rs#L1-L59
[winrar]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-archive/src/winrar.rs#L1-L10
[lock-win]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/Cargo.lock#L6093-L6110
[lock-mac]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-mac/Cargo.lock#L1739-L1756
[rarchive-registry]: https://crates.io/crates/rarchive
[rarchive-win]: https://github.com/gelenmedya/rarchive/tree/69d3753ba72bf9eb0361587bed626ddbac459f47
[rarchive-mac]: https://github.com/gelenmedya/rarchive/tree/092cfa75fa41b84962882815ed399e84a7968ea8
[rars]: https://github.com/bitplane/rars
[win-bench]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/bench.rs#L384-L506
[win-runs]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/bench.rs#L446-L482
[mac-bench]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/macos/Sources/RustyFiles/SpeedTest.swift#L36-L95
[engine-bench]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/bench.rs#L483-L534
[engine-runs]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/bench.rs#L289-L325
[shell-copy]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/bench.rs#L582-L587
[list-example]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/examples/list_bench.rs#L99-L114
[copy-example]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/examples/copybench.rs
[search-example]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/examples/search_bench.rs
[walk-workers]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-win/src/search.rs#L240-L264
[rar-numbers]: https://github.com/gelenmedya/rarchive/blob/69d3753ba72bf9eb0361587bed626ddbac459f47/docs/olcumler.md
[numbers]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/README.md#how-fast
[arke-core]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/lib.rs
[arke-api]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/docs/integration.md
[arke-dir]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/service.rs#L480-L586
[arke-build]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/index.rs#L1024-L1099
[arke-index]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/index_service.rs#L1-L25
[arke-walk]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/search.rs#L1-L47
[arke-copy]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/win_fast_copy.rs
[arke-queue]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/app/src/op_queue.rs#L1-L11
[arke-archive]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/archive.rs#L1-L18
[arke-zip]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/crates/core/src/archive/zip_parallel.rs#L1-L42
[arke-numbers]: https://github.com/Koimsurai/Arke/blob/31798fc3a993e90c336ddb731c1349cbdbf318eb/README.md#performance
[arke-harness]: https://github.com/gelenmedya/rustyfiles/blob/d53c881017a2e87935a4431e166b43902ecc546e/crates/rf-app/src/bench.rs#L673-L768
