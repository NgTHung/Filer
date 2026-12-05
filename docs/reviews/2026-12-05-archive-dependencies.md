# Archive dependencies for Filer core

Filer reads archive listings in three places. One backend could reduce
the dependencies each site needs to understand and remove the archive
build's C and C++ dependencies. The choice has to preserve ZIP browsing
and let Filer list large compressed tarballs without retaining their contents.

## What Filer uses

The archive feature declares seven format and codec dependencies and
can add `unrar` as an eighth. A locked Cargo tree shows C through
`xz2 → lzma-sys` and through `zstd → zstd-sys`. Filer enables the latter
both directly and through ZIP's default features. Optional RAR adds
`unrar_sys`, which compiles C++. Bzip2 uses the Rust
`libbz2-rs-sys` backend. [Core manifest][filer-manifest]

ZIP is the archive format used for directory browsing. The ZIP provider
opens a seekable provider reader. Archive metadata also lists TAR,
compressed TAR and 7z, and can list RAR. It counts decompressed bytes
for standalone gzip, bzip2, XZ and Zstandard. Archive preview reads ZIP
and TAR and sends some other archive MIME types to the plain TAR parser.
That call path needs its own fixture checks during a backend change.
[ZIP provider][archive-vfs] · [Metadata extractor][archive-metadata] ·
[Archive preview][archive-preview]

## Candidate fit

| Candidate | What it can replace | Decision |
| --- | --- | --- |
| `hivepack` 0.14.0 | All Filer archive codecs and containers, with optional RAR | First candidate for a single dependency. It streams TAR and decodes Zstandard inside ZIP in Rust. RAR carries UnRAR's license. [Manifest][hivepack-manifest] · [License][hivepack-license] |
| `unarc-rs` 0.8.1 | All Filer format families through one listing and reading API | Whole-tarball buffering makes it a poor fit for interactive listing. Its pure-Rust feature selection omits Zstandard decoding inside ZIP. [Crate documentation][unarc-docs] · [TAR.GZ source][unarc-tgz] |
| `rarchive` 0.1.1 | ZIP, RAR and 7z | Covers three containers. TAR and standalone compressed streams need other readers. [Format support][rarchive-docs] |
| `oxiarc-archive` 0.4.2 | ZIP, TAR, 7z and standalone compressed streams | Its documented format set omits RAR. ZIP stream support has method and data-descriptor restrictions. [Format support][oxiarc-docs] · [ZIP stream source][oxiarc-zip] |
| `compress-tools` 0.16.1 | Broad format coverage through libarchive | Requires a native libarchive installation. [Build requirements][compress-tools] |
| `tokimo-universal-archiver` | One interface over the same format families | Its dependency list includes `unrar`, `xz2` and `zstd`. [Dependency list][tokimo] |

## Hivepack

Hivepack 0.14.0 is the strongest single-dependency candidate. It lists ZIP,
TAR, 7z and optional RAR, and streams gzip, bzip2, XZ and Zstandard through
`open::Opener` into the TAR reader or an I/O sink. ZIP includes Zstandard
method 93, Deflate64 and PPMd. The crate supplies format-specific readers,
so Filer still needs one internal place to map their entries into the rows
used by metadata, preview and browsing. [Manifest][hivepack-manifest] ·
[Streaming opener][hivepack-open] · [ZIP methods][hivepack-zip-methods]

Hivepack's ZIP and RAR modules accept positional readers through separate
`ReadAt` traits. Filer's provider supplies an owned `ReadSeek` instead.
A local adapter can preserve provider access. Its cost should be measured
on a large ZIP before changing the browsing backend. The `rar` feature is
a Rust port of UnRAR and retains UnRAR's license. It can stay opt-in.
The package manifest lists UnRAR among its licenses even when the RAR
module is excluded from the build. [ZIP source][hivepack-zip-source] ·
[RAR source][hivepack-rar] · [License terms by feature][hivepack-license]

An isolated Linux x86-64 build of Hivepack 0.14.0 disabled default features,
enabled `open,zip,tar,sevenz,rar` and set `CC` and `CXX` to `/bin/false`.
It opened and read ZIP, method-93 ZIP, 7z, plain TAR, four compressed TAR
variants and the four standalone compression formats. RAR validation
listed the first entry of unarc-rs's `acid-70a.rar` fixture. This exercise
used a local file and small fixtures. The Filer provider integration,
Windows and format edge cases remain unverified.

## Memory cost of listing a compressed TAR

The fixture contains one 128 MiB zero-filled member. GNU tar and gzip
produced a 130,358-byte tarball. Each debug executable opened the archive,
checked the entry size and advanced to the end without retaining the
member. The table gives the median peak RSS from three Linux x86-64
subprocesses, measured with `wait4`. The streaming baseline uses the same
`tar::Archive` and `flate2::read::GzDecoder` as Filer's metadata path.
The figures describe memory on this fixture.

| Reader | Median peak RSS |
| --- | ---: |
| `tar` with a streaming `flate2` decoder | 12.1 MiB |
| `hivepack` streaming TAR reader | 11.7 MiB |
| `unarc-rs` unified TAR.GZ reader | 166.7 MiB |

The unarc-rs constructor expands the entire stream into a vector before
placing a TAR reader over it. Its `read_to` and `read_to_with_options` entry
APIs also allocate an output vector before writing. Opening RAR through
the generic reader reads the compressed archive into a vector. The
underlying `rars` crate exposes a seekable reader that avoids that copy.
[TAR.GZ constructor][unarc-tgz] · [Unified reader source][unarc-unified] ·
[RAR reader source][unarc-rar] · [Seekable RAR API][rars-reader]

## Zstandard build options

unarc-rs 0.8.1 built on the same Linux host with default features disabled
and `CC` and `CXX` set to `/bin/false`. ZIP, 7z, RAR, TAR and all four stream
formats and corresponding TAR variants passed small reads. This feature
selection leaves out Zstandard as a ZIP member codec while keeping
standalone Zstandard and TAR.ZST. ZIP 9.9.0's `zstd-rs` and zstd 0.14.5's
`rust-backend` restored the method-93 ZIP round trip. On Linux x86-64 the
resolved `libzstd-rs-sys` 0.0.1-prerelease.2 used `cc` to assemble an amd64
routine and failed with the compiler disabled. Hivepack read the same
method-93 ZIP in its compiler-disabled build. [unarc-rs features][unarc-features] ·
[ZIP backend feature][zip-rust-zstd] · [Assembly build script][zstd-rs-build]

A focused alternative uses `rars` to replace optional `unrar`,
`lzma-rust2` for XZ, and `structured-zstd` for standalone Zstandard streams
and TAR.ZST. An isolated compiler-disabled build read both streaming TAR
variants, listed a RAR member through the seekable RAR API, and retrieved
method-93 ZIP metadata from the central directory using ZIP 9.9.0 without
its Zstandard codec. That ZIP check covers Filer's listing operation.
It leaves payload decoding for a future archive-member read path.
[XZ reader][lzma-rust2] · [Zstandard reader][structured-zstd] ·
[ZIP 9.9.0 source][zip-rust-zstd]

[hivepack-manifest]: https://github.com/hivepaas/hivepack-rs/blob/b854b95bc9b3742ccc1eb8fffd0d0137cde17801/crates/hivepack/Cargo.toml
[hivepack-open]: https://github.com/hivepaas/hivepack-rs/blob/b854b95bc9b3742ccc1eb8fffd0d0137cde17801/docs/open.md
[hivepack-zip-methods]: https://github.com/hivepaas/hivepack-rs/blob/b854b95bc9b3742ccc1eb8fffd0d0137cde17801/crates/hivepack/src/zip/source_compress.rs
[hivepack-zip-source]: https://github.com/hivepaas/hivepack-rs/blob/b854b95bc9b3742ccc1eb8fffd0d0137cde17801/crates/hivepack/src/zip/source.rs
[hivepack-rar]: https://github.com/hivepaas/hivepack-rs/blob/b854b95bc9b3742ccc1eb8fffd0d0137cde17801/crates/hivepack/src/rar/mod.rs
[hivepack-license]: https://github.com/hivepaas/hivepack-rs/blob/b854b95bc9b3742ccc1eb8fffd0d0137cde17801/crates/hivepack/LICENSE.md
[unarc-tgz]: https://github.com/mkrueger/unarc-rs/blob/51c06b434995940b64b1b5e2f6b97d5f1b19680d/crates/unarc-rs/src/tgz/mod.rs
[unarc-unified]: https://github.com/mkrueger/unarc-rs/blob/51c06b434995940b64b1b5e2f6b97d5f1b19680d/crates/unarc-rs/src/unified.rs
[unarc-rar]: https://github.com/mkrueger/unarc-rs/blob/51c06b434995940b64b1b5e2f6b97d5f1b19680d/crates/unarc-rs/src/rar/rar_archive.rs
[rars-reader]: https://docs.rs/rars/0.12.4/rars/struct.ArchiveReader.html#method.read_reader
[unarc-features]: https://github.com/mkrueger/unarc-rs/blob/51c06b434995940b64b1b5e2f6b97d5f1b19680d/crates/unarc-rs/Cargo.toml
[zip-rust-zstd]: https://github.com/zip-rs/zip2/blob/v9.9.0/Cargo.toml
[zstd-rs-build]: https://docs.rs/crate/libzstd-rs-sys/0.0.1-prerelease.2/source/build.rs
[lzma-rust2]: https://docs.rs/lzma-rust2/latest/lzma_rust2/struct.XzReader.html
[structured-zstd]: https://docs.rs/structured-zstd/0.4.4/structured_zstd/decoding/struct.StreamingDecoder.html

## Migration scope

For a single dependency, evaluate Hivepack behind one internal entry
listing interface shared by the three callers. Use the existing ZIP
provider tests with additional fixtures for filename decoding,
ZIP64, empty directories and Zstandard entries. Compare first listing
and peak memory on a large ZIP as well as a large tarball. Verify the
provider adapter on Windows and Linux. For 7z, test solid archives and
keep compressed sizes distinct from folder sizes. For RAR, compare
legacy and RAR5 header listings with the existing feature enabled.
[Filer ZIP provider tests][archive-vfs-tests]

If removing the UnRAR licensing dependency is also a requirement,
`rars` is Apache-2.0 and supports an owned seekable input. Filer can
adopt the focused codec replacements under the same listing interface.
[RAR crate license][rars-package] · [Seekable RAR API][rars-reader]

The probes ran outside the workspace with Rust 1.100.0 and establish
format and build feasibility on one Linux host.

[filer-manifest]: ../../crates/filer-core/Cargo.toml
[archive-vfs]: ../../crates/filer-core/src/vfs/archive.rs
[archive-metadata]: ../../crates/filer-core/src/services/metadata/extractors/archive.rs
[archive-preview]: ../../crates/filer-core/src/services/preview/providers/archive.rs
[archive-vfs-tests]: ../../crates/filer-core/src/tests/vfs/vfs_test/segmented_location_tests.rs
[unarc-docs]: https://docs.rs/crate/unarc-rs/0.8.1
[rars-package]: https://docs.rs/crate/rars/0.12.4/source/Cargo.toml
[rarchive-docs]: https://docs.rs/rarchive/0.1.1/rarchive/
[oxiarc-docs]: https://docs.rs/oxiarc-archive/0.4.2/oxiarc_archive/
[oxiarc-zip]: https://docs.rs/oxiarc-archive/latest/src/oxiarc_archive/zip/stream.rs.html
[compress-tools]: https://docs.rs/crate/compress-tools/0.16.1/source/README.md
[tokimo]: https://github.com/tokimo-lab/tokimo-package-universal-archiver#dependencies
