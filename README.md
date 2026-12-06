# rrepo-server

Local prototype of a bucket-backed R package repository.

The Rust workspace lives in `server/`. It currently contains:

- `r-archive`: archive handling vendored from rrepo-org/r-package-installer.
- `rrepo-server`: an Axum server for source and binary repositories, with explicit source-index rebuilding.

Within the server crate, `cli.rs` owns Clap arguments and validation; `main.rs`
owns startup and command dispatch. `http/archive.rs` declares source and binary
archive routes beside their handlers; `http/index.rs` does the same for indexes.
`http/mod.rs` combines both routers and shares streaming, HEAD handling, headers,
and HTTP errors. `storage.rs` handles Azure blob I/O. The `repository/` module coordinates
rebuilds, with object-key rules in `layout.rs` and metadata validation/index
assembly in `index.rs`. `lib.rs` declares modules and exports the public API.

Start the server with one command after setting the storage environment variables:

```sh
cargo run --manifest-path server/Cargo.toml -p rrepo-server
```

The compiled `rrepo-server` binary accepts the same configuration. No config file
or subcommand is required. Storage settings are mandatory; Azurite credentials
are used only by the integration test.

| Flag | Environment variable | Purpose |
| --- | --- | --- |
| `--endpoint` | `RREPO_BLOB_ENDPOINT` | Blob service URL; include the account path for Azurite |
| `--container` | `RREPO_CONTAINER` | Existing Azure Blob container (equivalent to a bucket) |
| `--account` | `RREPO_STORAGE_ACCOUNT` | Storage account name |
| `--access-key` | `RREPO_STORAGE_KEY` | Storage account key |
| `--listen` | `RREPO_LISTEN` | HTTP address, defaults to `127.0.0.1:8080` |

Configuration and container access are checked at startup. Startup does not
list archives, create containers, extract descriptions, or rebuild indexes.
Use `RUST_LOG` to control logging; Ctrl-C or SIGTERM shuts it
down gracefully. This prototype uses shared-key storage access and has no HTTP
authentication yet.

HTTP contribution paths:

| Target | Contribution path | Archive format |
| --- | --- | --- |
| Source | `/src/contrib` | `<package>_<version>.tar.gz` |
| Windows x86_64 | `/bin/windows/contrib/<r-series>` | `<package>_<version>.zip` |
| macOS | `/bin/macosx/<platform>/contrib/<r-series>` | `<package>_<version>.tgz` |
| Linux | `/bin/linux/<platform>/contrib/<r-series>` | `<package>_<version>[_R_<triplet>].tar.gz` |

Each contribution path has **separately registered** `/PACKAGES`, `/PACKAGES.gz`,
and `/<archive>` routes, all supporting GET and HEAD. Archive handlers do not
interpret index filenames. `/healthz` provides process health. Raw `/blobs`
listing and download routes are not exposed.

R series are numeric major/minor values such as `4.5` and `4.6`. macOS platform
labels include `big-sur-arm64`, `big-sur-x86_64`, and `sonoma-arm64`; Linux labels
include `ubuntu-24.04-x86_64`. Platform path components preserve the caller's
target choice. Windows and macOS paths follow the published
[Windows](https://cran.r-project.org/bin/windows/contrib/) and
[macOS](https://cran.r-project.org/bin/macosx/) CRAN layouts. The Linux namespace
is this project's convention; it is not a standard CRAN binary repository URL.

Downloads preserve content type, length, and ETag. Write methods return 405.
Missing indexes return 404; serving never constructs them on demand.

Storage layout:

```text
packages/source/<package>/<version>/<package>_<version>.tar.gz
packages/source/<package>/<version>/DESCRIPTION
indexes/source/PACKAGES
indexes/source/PACKAGES.gz
packages/binary/<target>/<r-series>/<package>/<version>/<archive>
indexes/binary/<target>/<r-series>/PACKAGES
indexes/binary/<target>/<r-series>/PACKAGES.gz
```

Binary storage targets are `windows-x86_64`, `macos-<platform>`, and
`linux-<platform>`. For example, an Apple Silicon Big Sur binary for R 4.5 lives
under `packages/binary/macos-big-sur-arm64/4.5/`. Archive bytes and original
filenames are preserved, including Linux's optional `_R_<triplet>` suffix.

Archives and their paths are authoritative. DESCRIPTION sidecars are exact bytes
extracted from the archive. Index records are assembled in memory using
`rrepo-org/r-metadata-rs`'s published DESCRIPTION and PACKAGES crates. The current
index includes every stored version, ordered deterministically by object key.

Run explicit rebuilding with the same storage environment variables:

```sh
# Regenerate indexes from existing descriptions; no archive downloads.
cargo run --manifest-path server/Cargo.toml -p rrepo-server -- rebuild

# Sequentially re-extract all descriptions, repair sidecars, then rebuild indexes.
cargo run --manifest-path server/Cargo.toml -p rrepo-server -- rebuild --full
```

With the compiled binary on your PATH and storage environment variables set:

```sh
rrepo-server                 # Start the read-only server.
rrepo-server rebuild         # Rebuild indexes from saved descriptions.
rrepo-server rebuild --full  # Re-extract descriptions and rebuild indexes.
```

When using flags instead of environment variables, place storage flags before
the subcommand. Rebuilding requires storage write access; the HTTP server only
reads. Directly seeded source archives need a full rebuild before appearing in indexes.
Ordinary rebuilding fails if a description is missing or invalid. Orphaned
sidecars are ignored; an empty repository produces empty indexes.

All descriptions must validate and agree with archive paths before indexes are
written. Versions use R's numeric equality, so `1.0` and `1.0.0` are equivalent;
index entries retain the version spelling and filename from the archive path.
Full rebuilding preserves unchanged sidecars. It downloads one archive
at a time (up to 256 MiB compressed), reads up to 512 MiB of expanded tar data,
and limits each DESCRIPTION to 1 MiB. Gzip checksums are verified. No package code
is executed and no archive files are extracted to disk.

Run one rebuild at a time and pause external archive changes while rebuilding.
The two index objects are written separately, so a storage failure during
publication can leave them from different runs; rerun rebuilding to recover.
Validation failures leave previous indexes intact. Rebuilding is not a bucket
transaction or a background watcher.

Rebuild commands currently operate on source packages only. Binary routes serve
existing archives and indexes; their indexes must be seeded separately. Binary
index generation, upload/delete APIs, latest-only indexes, Entra authentication,
Docker publishing, and Terraform modules remain future work.

The workspace uses [cargo-nextest](https://nexte.st/) for unit and integration
tests. Install it once with `cargo install cargo-nextest --locked` if needed.
Reporting settings live in `server/.config/nextest.toml`.

Run the workspace checks from the repository root:

```sh
cargo fmt --manifest-path server/Cargo.toml --all --check
cargo nextest run --manifest-path server/Cargo.toml --workspace --all-targets --locked
cargo test --manifest-path server/Cargo.toml --workspace --doc --locked
cargo clippy --manifest-path server/Cargo.toml --workspace --all-targets --locked -- -D warnings
```

Documentation tests run separately because Nextest does not run them.

The integration tests require a running Docker daemon. Testcontainers starts
Azurite on dynamically assigned ports, creates and seeds a temporary container,
then checks that raw HTTP blob access is unavailable, streamed downloads, empty
and missing files, HEAD requests, and rejection of writes. Testcontainers
removes the emulator afterward. No Azure account is needed.
The repository test seeds four pinned source archives from three finccam packages,
invokes the real rebuild CLI, starts the actual server process, and verifies
CRAN responses, restart behavior, missing/altered-description recovery, and
direct bucket additions/deletions. It compares storage ETags before and after
serving to ensure startup does not write. The fixtures and their provenance are
in `server/crates/rrepo-server/tests/fixtures/`.
The binary route test seeds all 17 published binary archives from the pinned
Sentry and Azure Identity releases, along with explicit per-target indexes.
It checks exact downloads, both index formats, platform/R-series separation,
HEAD, write rejection, and invalid paths. ISO currencies remains source-only.
The fixture enables Azurite's loose mode because the SDK requests CRC64 headers
on small ranged reads, which Azurite does not implement. Downloads are compared
byte-for-byte in the test; Azure CRC64 behavior is not covered by the emulator.

See `server/crates/r-archive/VENDORED.md` for the upstream revision, license,
and local changes.
