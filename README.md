# rrepo-server

Local prototype of a bucket-backed R package repository.

The Rust workspace lives in `server/`. It currently contains:

- `r-archive`: archive handling vendored from rrepo-org/r-package-installer.
- `rrepo-server`: an Axum server for source and binary repositories, with explicit source-index rebuilding.

Within the server crate, `cli.rs` owns Clap arguments and validation; `main.rs`
owns startup and command dispatch. `http/archive.rs` declares source and binary
archive routes beside their handlers; `http/index.rs` does the same for indexes.
`http/mod.rs` combines both routers and shares streaming, HEAD handling, headers,
and HTTP errors. `storage/` provides a concrete Azure/S3 enum, with SDK-specific I/O in `azure.rs`
and `s3.rs`. The `repository/` module coordinates
rebuilds, with object-key rules in `layout.rs` and metadata validation/index
assembly in `index.rs`. `lib.rs` declares modules and exports the public API.

Start the server with one command after setting the storage environment variables:

```sh
cargo run --manifest-path server/Cargo.toml -p rrepo-server
```

The compiled `rrepo-server` binary accepts the same configuration. No config file
or subcommand is required. Select a provider and an existing bucket; credentials
come from that provider's SDK.

| Flag | Environment variable | Purpose |
| --- | --- | --- |
| `--storage azure\|s3` | `RREPO_STORAGE` | Storage provider (required) |
| `--bucket` | `RREPO_BUCKET` | Existing Azure blob container or S3 bucket (required) |
| `--endpoint` | `RREPO_ENDPOINT` | Optional service URL override; include the account path for Azurite |
| `--azure-storage-account` | `RREPO_AZURE_STORAGE_ACCOUNT` | Azure storage account name (required for Azure) |
| `--azure-credential` | `RREPO_AZURE_CREDENTIAL` | `managed-identity` (default), `developer-tools`, or `workload-identity` |
| `--azure-ca-cert` | `RREPO_AZURE_CA_CERT` | Optional additional trusted PEM certificate for a custom Azure endpoint |
| `--s3-force-path-style` | `RREPO_S3_FORCE_PATH_STYLE` | Path-style S3 addressing for an emulator or compatible service |
| `--listen` | `RREPO_LISTEN` | HTTP address, defaults to `127.0.0.1:8080` |

Azure uses `azure_identity` 1.0 credential implementations. Managed identity is
the default for deployment; `developer-tools` uses developer logins such as
Azure CLI, and `workload-identity` uses the SDK's workload identity environment
configuration. The public Azure service endpoint is derived from the storage
account unless overridden. Entra authentication requires HTTPS.

```sh
rrepo-server --storage azure --azure-storage-account mypackages --bucket cran

# Developer login already established with Azure CLI or another supported tool.
rrepo-server --storage azure --azure-storage-account mypackages --bucket cran \
  --azure-credential developer-tools
```

S3 uses the AWS SDK's normal credential and region provider chains, including
standard environment variables, profiles, and workload credentials. There are
no duplicate application flags for AWS keys or region.

```sh
AWS_PROFILE=development AWS_REGION=eu-central-1 \
  rrepo-server --storage s3 --bucket my-r-packages
```

Configuration and bucket access are checked at startup. Startup does not
list archives, create buckets, extract descriptions, or rebuild indexes.
Use `RUST_LOG` to control logging; Ctrl-C or SIGTERM shuts it down gracefully.
HTTP routes remain read-only and have no HTTP authentication yet. Serving needs
read access; rebuilding additionally needs list and write access.

This replaces the previous Azure-only `--container`, `--account`, and
`--access-key` options and their environment variables. The endpoint environment
variable is now `RREPO_ENDPOINT`.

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

Run the workspace checks from the repository root:

```sh
cargo fmt --manifest-path server/Cargo.toml --all --check
cargo nextest run --manifest-path server/Cargo.toml --workspace --all-targets --locked
cargo test --manifest-path server/Cargo.toml --workspace --doc --locked
cargo clippy --manifest-path server/Cargo.toml --workspace --all-targets --locked -- -D warnings
```

Documentation tests run separately because Nextest does not run them.

The integration tests require a running Docker daemon. Shared scenarios live in
`tests/scenarios/`; `tests/support/` handles backend provisioning, subprocesses,
and fixture bytes. Each scenario runs against Azure and S3. Environment changes
are confined to child processes; tests do not alter the runner's credentials.

- **Azure:** Testcontainers starts Azurite with HTTPS and OAuth basic mode. The
  fixture generates a temporary CA/server certificate and serves a dummy token
  from a local App Service-style identity endpoint. The actual CLI uses the real
  `ManagedIdentityCredential` to obtain that token. Azurite checks basic token
  claims, not signatures or RBAC. No Azure account, shared keys, or SAS is needed.
- **S3:** Testcontainers starts a pinned LocalStack Community `4.5.0` image. The
  actual CLI loads dummy AWS credentials and region through the normal SDK chain.
  This is a legacy, account-free fixture image; current LocalStack distribution
  requirements differ. The fixture checks object operations, not AWS IAM fidelity.

Testcontainers removes the emulators afterward. Tests check streamed downloads,
empty/missing files, HEAD requests, rejection of writes, and unavailable raw blob
routes. The repository scenario seeds four pinned source archives from three
finccam packages, invokes both rebuild modes, and checks restart behavior,
missing/altered-description recovery, and direct bucket additions/deletions.
Storage ETags before and after serving verify that startup does not write.

The binary scenario seeds all 17 published archives from the pinned Sentry and
Azure Identity releases, with explicit per-target indexes. It checks exact bytes,
both index formats, platform/R-series separation, HEAD, write rejection, and
invalid paths. ISO currencies remains source-only. Fixtures and provenance are
in `server/crates/rrepo-server/tests/fixtures/`.

See `server/crates/r-archive/VENDORED.md` for the upstream revision, license,
and local changes.
