# rrepo-server

Local prototype of a bucket-backed R package repository.

The Rust workspace lives in `server/`. It currently contains:

- `r-archive`: archive handling vendored from rrepo-org/r-package-installer.
- `rrepo-server`: an Axum server for source repositories, with explicit index rebuilding.

Within the server crate, `cli.rs` owns Clap arguments and validation; `main.rs`
owns startup and command dispatch. `http.rs` handles routes and HTTP responses,
and `storage.rs` handles Azure blob I/O. The `repository/` module coordinates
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

HTTP routes:

- `GET /src/contrib/PACKAGES` and `PACKAGES.gz`: persisted source indexes.
- `GET /src/contrib/<package>_<version>.tar.gz`: the original source archive.
  These routes also support `HEAD`. Use the server root as the R repository URL.
- `GET /healthz`: process health.
- `GET /blobs`: JSON listing with `blobs` (name and size) and `next_marker`.
  Optional query parameters: `prefix`, `limit` (1–5000), and `marker` from the
  previous page. URL-encode query values.
- `GET /blobs/<key>`: stream a blob, including nested keys.
- `HEAD /blobs/<key>`: blob headers without downloading the body.

Downloads preserve content type, length, and ETag. Write methods return 405.
Missing indexes return 404; serving never constructs them on demand.

Storage layout:

```text
packages/source/<package>/<version>/<package>_<version>.tar.gz
packages/source/<package>/<version>/DESCRIPTION
indexes/source/PACKAGES
indexes/source/PACKAGES.gz
```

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
reads. Directly seeded archives need a full rebuild before appearing in indexes.
Ordinary rebuilding fails if a description is missing or invalid. Orphaned
sidecars are ignored; an empty repository produces empty indexes.

All descriptions must validate and agree with archive paths before indexes are
written. Full rebuilding preserves unchanged sidecars. It downloads one archive
at a time (up to 256 MiB compressed), reads up to 512 MiB of expanded tar data,
and limits each DESCRIPTION to 1 MiB. Gzip checksums are verified. No package code
is executed and no archive files are extracted to disk.

Run one rebuild at a time and pause external archive changes while rebuilding.
The two index objects are written separately, so a storage failure during
publication can leave them from different runs; rerun rebuilding to recover.
Validation failures leave previous indexes intact. Rebuilding is not a bucket
transaction or a background watcher.

This increment serves source packages. Binary CRAN layouts, upload/delete APIs,
latest-only indexes, Entra authentication, Docker publishing, and Terraform
modules remain future work. The vendored crate retains its existing ZIP/gzip/XZ
binary extraction API for that later work.

Run the workspace checks with:

```sh
cargo fmt --manifest-path server/Cargo.toml --all --check
cargo test --manifest-path server/Cargo.toml --workspace --locked
cargo clippy --manifest-path server/Cargo.toml --workspace --all-targets --locked -- -D warnings
```

The integration tests require a running Docker daemon. Testcontainers starts
Azurite on dynamically assigned ports, creates and seeds a temporary container,
then checks pagination, prefix filtering, streamed downloads, empty and missing
blobs, encoded keys, HEAD requests, and rejection of writes. Testcontainers
removes the emulator afterward. No Azure account is needed.
The repository test seeds four pinned source archives from three finccam packages,
invokes the real rebuild CLI, starts the actual server process, and verifies
CRAN responses, restart behavior, missing/altered-description recovery, and
direct bucket additions/deletions. It compares storage ETags before and after
serving to ensure startup does not write. The fixtures and their provenance are
in `server/crates/rrepo-server/tests/fixtures/`.
The fixture enables Azurite's loose mode because the SDK requests CRC64 headers
on small ranged reads, which Azurite does not implement. Downloads are compared
byte-for-byte in the test; Azure CRC64 behavior is not covered by the emulator.

See `server/crates/r-archive/VENDORED.md` for the upstream revision, license,
and local changes.
