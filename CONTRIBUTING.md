# Contributing

## Build locally

Install Rust through [rustup](https://rustup.rs/). The repository pins its toolchain
in `rust-toolchain.toml`.

Run the following commands from the repository root.

```sh
cargo build --workspace --locked
cargo run -p rrepo-server -- --help
# Install the CLI on your PATH for manual testing:
cargo install --path crates/rrepo-server --locked
```

## Workspace structure

The repository root is the Cargo workspace. It contains:

- `r-archive`: archive handling vendored from rrepo-org/r-package-installer.
- `rrepo-server`: an Axum server for source and binary repositories, with explicit index rebuilding and local batch upload/delete commands.

Within the server crate, `cli.rs` owns Clap arguments and validation; `main.rs`
owns argument parsing, logging setup, dispatch, and error reporting. Each handler
in `commands/` owns its connection prompts, form lifecycle, and progress cleanup.
Commands own writer locks, scheduling, and native Cliclack progress alongside each
operation; repository and storage functions do not depend on terminal widgets.
`connection.rs` holds complete Azure/S3 repository settings, the shared connection
form, and private TOML history handling. Saved settings deserialize independently
of Clap arguments. `error.rs` defines CLI diagnostics. `http/archive.rs` declares source and binary
archive routes beside their handlers; `http/index.rs` does the same for indexes.
`http/mod.rs` combines both routers and shares streaming, HEAD handling, headers,
and HTTP errors. `storage/` provides `StorageClient`, wrapping an Azure/S3 backend and a shared semaphore,
with SDK-specific I/O in `azure.rs` and `s3.rs`. Settings are named
`repository_config`; configured backend clients are named `storage_client`.
Within `repository/`, `rebuild.rs` provides inventory and description operations,
and `lock.rs` provides the writer lock. `repository/upload.rs` inspects archives
and checks destinations; `repository/delete.rs` selects matching artifacts.
The corresponding command modules own the workflows; upload and delete share
the index-refresh workflow in `commands/rebuild.rs`.
`metadata.rs` interprets binary target metadata. Object-key rules live in `layout.rs`, with metadata
validation and index assembly in `index.rs`. `lib.rs` exports the reusable HTTP,
repository, and storage API; CLI modules belong only to the binary.

## Checks and fixtures

The workspace uses [cargo-nextest](https://nexte.st/) for unit and integration
tests. Install it once with `cargo install cargo-nextest --locked` if needed.

Run the workspace checks from the repository root:

```sh
cargo fmt --all --check
cargo nextest run --workspace --all-targets --locked
cargo test --workspace --doc --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Documentation tests run separately because Nextest does not run them.

The integration tests require a running Docker daemon. Tests live in
`tests/integration/`, grouped into reads, binaries, rebuilding, locking, mutations,
and package managers. Backend modules
contain their Azure and S3 tests beside shared assertions. The `support/`
module handles backend provisioning, subprocesses, and fixture bytes. Environment changes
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
  This image ignores `If-Match` on deletes, so the S3 stale-release test is
  explicitly ignored. Azure exercises that protection; S3 still tests lock
  acquisition, waiting, ordinary release, and manual recovery. Real S3 conditional
  deletion is not verified by this fixture. See the
  [LocalStack conditional-delete issue](https://github.com/localstack/localstack/issues/13894).

Testcontainers removes the emulators afterward. Tests check streamed downloads,
empty/missing files, HEAD requests, rejection of writes, and unavailable raw blob
routes. The rebuild tests seed four pinned source archives from three
finccam packages, invoke both rebuild modes, and check restart behavior,
missing/altered-description recovery, and direct bucket additions/deletions.
Storage ETags before and after serving verify that startup does not write.
Locking tests also verify reads continue while a writer holds the lock and
cancelling a waiter leaves the owner's lock untouched. Full rebuild tests check
that earlier DESCRIPTION repairs persist if a later archive fails validation,
while existing indexes remain intact. Full rebuilds also exercise a concurrency
limit of one; storage tests verify that cloned clients share permits and streamed
downloads release them on EOF or drop.

The binary tests seed all 17 published archives from the pinned Sentry and
Azure Identity releases, with explicit per-target indexes. They check exact bytes,
both index formats, platform/R-series separation, HEAD, write rejection, and
invalid paths. ISO currencies remains source-only. Fixtures and provenance are
in `crates/rrepo-server/tests/fixtures/`; the static Rust metadata tables
and release provenance are in `tests/integration/data.rs` within the server crate.

The renv end-to-end test builds the runtime image and a separate `renv-client`
Bake target, then uses Testcontainers to run Azurite, the server image, and a
Posit R 4.6 Ubuntu Noble client. The client pins renv 1.3.1, the current release
when this test was added, and runs as `linux/amd64` to match the binary fixtures;
ARM hosts need Docker's amd64 emulation. The first run downloads/builds images;
subsequent runs reuse BuildKit caches. The test target is excluded from Bake's
default group and from the two application images.

The test seeds all four source and seventeen binary archives, assigning Linux
fixtures the R-compatible `noble-x86_64` label, and invokes `rebuild --full` inside
the server container. With one repository root, it checks that renv installs
`isocurrencies` from source and prefers the `azidentity` binary, then repeats
those checks after restoring a lockfile into an empty library. It also downloads
both source and binary forms of `azidentity` and checks their DESCRIPTION files.
The binary index explicitly excludes the source-only package. The test does not
compile `azidentity` from source or run Rig/RPX.

The mutation test automatically builds the Ubuntu CI image through Bake, copies
the package fixtures into it, and executes the actual `rrepo-server` CLI there.
It uses Azurite and the same simulated managed identity endpoint as the runtime
image test; no credentials or storage service need to be supplied by the caller.
This test is Azure-only. It uploads all 21 source/binary archives individually,
checks archives, DESCRIPTION sidecars, and both index formats, rejects invalid
inputs and overwrites, verifies `--force` repairs replaced bytes, and deletes a
package version across all targets while retaining other versions. It also checks
empty indexes, absent-version deletion, unchanged unrelated objects, and that
upload/delete wait for an existing writer lock. The CI image is therefore built
by the full test suite alongside the runtime and renv client images.

See `crates/r-archive/VENDORED.md` for the upstream revision, license,
and local changes.

## Build container images

Docker with Buildx is required. From the repository root:

```sh
docker buildx bake --load
# Build only the runtime image:
docker buildx bake runtime --load
# Override the local tags:
IMAGE=rrepo-server TAG=preview docker buildx bake --load
```

The default group builds `rrepo-server:dev` and `rrepo-server:dev-ci` for the
builder's platform. Bake does not push them. The `renv-client` target is test-only
and is built automatically by the integration test. BuildKit caches Cargo downloads
and compilation; fixture archives and local credentials are excluded from the
application build context.

See [RELEASING.md](RELEASING.md) for release tooling and publication.
