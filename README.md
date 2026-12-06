# rrepo-server

Manage a CRAN repository in Azure Blob Storage or S3, with optional HTTP serving.
Part of the RPX/Rrepo ecosystem; separate from the managed Rrepo product.

Release preparation for **0.1.0** uses Cargo Dist for native binaries and installers,
and Docker Bake for the runtime and Ubuntu CI images. See [RELEASING.md](RELEASING.md)
for signing, supported platforms, and the release process. The project is
[MIT licensed](LICENSE); vendored code retains its own license.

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

Start the server with one command after setting the storage environment variables:

```sh
cargo run -p rrepo-server -- serve
```

Clap requires a subcommand and handles missing-command help itself (exit code 2).
Use `rrepo-server --help` for help with a successful exit, or `rrepo-server serve`
to start the server; incomplete configuration still reports the missing fields.

The compiled `rrepo-server` binary accepts the same configuration. Serving needs
explicit storage configuration through flags or environment variables. Interactive
commands such as `rrepo-server upload` and `rrepo-server delete` can instead select
a recent connection or prompt for a new one. Credentials come from the provider's SDK.

| Flag | Environment variable | Purpose |
| --- | --- | --- |
| `--storage azure\|s3` | `RREPO_STORAGE` | Storage provider (required) |
| `--bucket` | `RREPO_BUCKET` | Existing Azure blob container or S3 bucket (required) |
| `--endpoint` | `RREPO_ENDPOINT` | Optional service URL override; include the account path for Azurite |
| `--azure-storage-account` | `RREPO_AZURE_STORAGE_ACCOUNT` | Azure storage account name (required for Azure) |
| `--azure-ca-cert` | `RREPO_AZURE_CA_CERT` | Optional additional trusted PEM certificate for a custom Azure endpoint |
| `--s3-force-path-style` | `RREPO_S3_FORCE_PATH_STYLE` | Path-style S3 addressing for an emulator or compatible service |
| `--storage-concurrency` | `RREPO_STORAGE_CONCURRENCY` | Positive storage concurrency limit; defaults to `8` |
| `--listen` | `RREPO_LISTEN` | HTTP address, defaults to `127.0.0.1:8080` |

The concurrency budget is shared by all clones of the configured client, including
HTTP downloads. A streamed response holds its permit until EOF or cancellation.
Rebuild and upload also bound whole archive jobs by the same limit, including
extraction and sidecar publication. A batch upload holds one writer lock and
refreshes each affected index after all archives succeed. If a job fails, no new
archive jobs start; active jobs finish before the error is returned, and the lock
is retained for manual recovery. This is a per-process limit, not a bucket-wide limit;
writer locking remains separate. It is a runtime option, not saved in connection
history. Flags follow the command: `rrepo-server rebuild --storage-concurrency 4`.
`serve`, `upload`, `delete`, and `rebuild` expose this setting; `lock` and
`unlock` use the default budget. `--listen` belongs only to `serve`.

Recent connections are stored in `connections.toml` in the user config directory,
using `directories::ProjectDirs::from("org", "rrepo", "rrepo-server")`, matching
RPX's qualifier and organization:

- macOS: `~/Library/Application Support/org.rrepo.rrepo-server/connections.toml`
- Linux: `$XDG_CONFIG_HOME/rrepo-server/connections.toml`, or
  `~/.config/rrepo-server/connections.toml` when unset.
- Windows: `%APPDATA%\rrepo\rrepo-server\config\connections.toml`.

The file contains up to ten recently successful connections, most recent first:

```toml
[[connections]]
storage = "azure"
bucket = "packages"
azure-storage-account = "mypackages"
```

Optional endpoints, additional CA certificate paths, and S3 path-style addressing
are preserved. Credentials, tokens, and SDK identity selection are not saved.
Connections are remembered only after bucket access succeeds in an interactive
command; duplicates move to the front. Saving replaces the file atomically, and
a history-write failure warns without blocking the storage operation.
You can edit or remove entries in this TOML file.

With no storage arguments or environment settings, an interactive command offers
recent connections and **New connection**. Supplying any connection flags or
environment settings bypasses the connection form and requires complete, valid
configuration. Clap rejects incomplete argument groups before command dispatch;
they are never supplemented by prompts or history. Serving and noninteractive commands neither select from history
nor write it: they require explicit configuration. To retain history in Docker,
mount the container user's config directory persistently.

CLI arguments and the connection form produce the same complete Azure/S3 settings.
Required provider fields are present in that type; commands do not revalidate it.
Saved TOML deserializes directly into that same type, checking endpoints and
rejecting unknown or provider-inappropriate fields. Account and bucket names use
plain strings; the SDK and storage service handle their validity when connecting.

Azure tries the SDK's managed identity credential, then its Azure CLI credential.
On your machine, install Azure CLI and run `az login`; on Azure, enable managed
identity. The public service endpoint is derived from the storage account unless
overridden. Entra authentication requires HTTPS. Local integration tests simulate
the identity endpoint.

Automatic selection probes VM IMDS once with a one-second deadline and no retries;
configured managed-identity endpoints bypass this discovery step. Both successful
and unsuccessful discovery results are retained for the process lifetime, and
concurrent requests share initial selection. Normal token acquisition is not
limited to one second. Once a credential supplies a token, all clients and token
refreshes reuse that provider. Authentication failures after selection and storage
permission errors are reported without switching identities.

Optionally set `AZURE_TOKEN_CREDENTIALS=AzureCliCredential` or
`AZURE_TOKEN_CREDENTIALS=ManagedIdentityCredential` to use only that SDK credential.
Values are case-insensitive; empty/unset selects the automatic chain, and unknown
values are errors. Selection is read once per process. There is no auth CLI flag.
CLI-only mode skips managed-identity discovery entirely. Azure CLI must be installed
and authenticated in the same environment as the binary; the Docker images do not
include it.

```sh
rrepo-server serve --storage azure --azure-storage-account mypackages --bucket cran
```

**AWS S3 support is experimental, with best-effort emulator testing.** Azure is
the primary supported backend. The containerized upload/delete test covers Azure
only; the existing S3 tests cover reads, rebuilding, and basic writer locking,
with the conditional-delete limitation described below.

S3 uses the AWS SDK's normal credential and region provider chains, including
standard environment variables, profiles, and workload credentials. There are
no duplicate application flags for AWS keys or region.

```sh
AWS_PROFILE=development AWS_REGION=eu-central-1 \
  rrepo-server serve --storage s3 --bucket my-r-packages
```

Configuration and bucket access are checked at startup. Startup does not
list archives, create buckets, extract descriptions, or rebuild indexes.
Use `RUST_LOG` to control logging; Ctrl-C or SIGTERM shuts it down gracefully.
HTTP routes remain read-only and have no HTTP authentication yet. Serving needs
read access; rebuilding additionally needs list and write access, plus delete
access to the writer lock object.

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
include `noble-x86_64` (Ubuntu 24.04); existing labels such as
`ubuntu-24.04-x86_64` remain valid. Platform path components preserve the caller's
target choice. Windows and macOS paths follow the published
[Windows](https://cran.r-project.org/bin/windows/contrib/) and
[macOS](https://cran.r-project.org/bin/macosx/) CRAN layouts. Linux follows
[R 4.6's custom binary package types](https://cran.r-project.org/bin/windows/base/NEWS.R-4.6.2.html),
using a distribution/architecture label and R series. CRAN's Ubuntu APT repository is a different
protocol; its `noble-cran40` name does not select an R minor series.

For Ubuntu Noble x86_64, set the binary type before starting R (or in `.Renviron`):

```sh
R_PLATFORM_PKGTYPE=linux.binary.noble-x86_64 R
```

Then configure one repository root for both sources and binaries:

```r
options(repos = c(Rrepo = "https://repo.example"), pkgType = "both")
install.packages("azidentity")
```

R uses `/src/contrib` for sources and, on R 4.6, selects
`/bin/linux/noble-x86_64/contrib/4.6` for binaries. Source and binary indexes stay
separate; the client chooses a binary or falls back to source. Choose a label
matching the client's distribution and architecture. R's custom binary build
label accepts letters, digits, underscores, and hyphens, so use `noble-x86_64`
rather than a label containing periods such as `ubuntu-24.04-x86_64`.

Downloads preserve content type, length, and ETag. Write methods return 405.
Missing indexes return 404; serving never constructs them on demand.

Storage keys match the public CRAN contribution paths:

```text
src/contrib/<package>_<version>.tar.gz
src/contrib/<package>_<version>.DESCRIPTION
src/contrib/PACKAGES
src/contrib/PACKAGES.gz
bin/windows/contrib/<r-series>/<package>_<version>.zip
bin/macosx/<platform>/contrib/<r-series>/<package>_<version>.tgz
bin/linux/<platform>/contrib/<r-series>/<package>_<version>_R_<triplet>.tar.gz
.rrepo/write-lock
```

Each binary contribution directory also contains `PACKAGES`, `PACKAGES.gz`, and
one `<archive-stem>.DESCRIPTION` sidecar per archive. Sidecar names omit the whole
`.tar.gz`, `.tgz`, or `.zip` extension and retain Linux's optional `_R_<triplet>`
suffix. The HTTP server serves archives and indexes only, not sidecars.
Archive bytes and filenames are preserved. There is no separate hash metadata file.

This replaces the previous `packages/` and `indexes/` storage prefixes. Existing
repositories using those prefixes must relocate or re-upload their archives and
run `rebuild --full`; the old layout is not read automatically. Versions remain
in their contribution directory; there is no latest-only filtering or automatic
move into `Archive/`.

Archives and their paths are authoritative. DESCRIPTION sidecars are exact bytes
extracted from the archive. Index records are assembled in memory using
`rrepo-org/r-metadata-rs`'s published DESCRIPTION and PACKAGES crates. The current
index includes every stored version, ordered deterministically by object key.

Run explicit rebuilding with the same storage environment variables:

```sh
# Regenerate indexes from existing descriptions; no archive downloads.
cargo run -p rrepo-server -- rebuild

# Re-extract descriptions with bounded concurrency, repair sidecars, then rebuild indexes.
cargo run -p rrepo-server -- rebuild --full
```

With the compiled binary on your PATH and storage environment variables set:

```sh
rrepo-server                 # Show help.
rrepo-server serve           # Start the read-only server.
rrepo-server rebuild         # Rebuild source and binary indexes from saved descriptions.
rrepo-server rebuild --full  # Re-extract descriptions and rebuild indexes.
rrepo-server lock            # Show the current writer lock owner.
rrepo-server unlock          # Clear the current lock after stopping its writer.
```

When using flags instead of environment variables, place storage flags after
the subcommand. Rebuilding requires storage write and lock-delete access; the HTTP server only
reads. Directly seeded archives need a full rebuild before appearing in indexes.
Ordinary rebuilding fails if a description is missing or invalid. Orphaned
sidecars are ignored; an empty repository produces empty indexes.

All descriptions for a target must validate and agree with archive paths before
that target’s indexes are written. Versions use R's numeric equality, so `1.0` and
`1.0.0` are equivalent;
index entries retain the version spelling and filename from the archive path.
Full rebuilding validates and writes each changed DESCRIPTION individually,
preserving unchanged sidecars. It does not buffer all repaired descriptions.
Concurrent target workflows await their own archive batches, then publish their
indexes. Archive work suspends on one shared semaphore, sized from the configured
concurrency; the client separately bounds all storage I/O using the same setting.
A target never holds an archive permit while waiting for its batch or publishing
indexes. On failure, semaphore closure stops admission, and all admitted archive
and index work drains before returning, so writes cannot outlive lock release. Completed repairs and
published targets remain. Targets with incomplete records keep their previous
indexes; a failed index write can leave a partial update and retains the writer
lock. Index records are assembled in memory per target, in deterministic inventory
order.
Full rebuild lists package and index prefixes concurrently, then groups archive
metadata once, including existing empty index targets. Targeted refresh also
overlaps its listings within the storage limit.

Up to the configured number of archives are processed at once (eight by default,
up to 256 MiB compressed per archive), reading up to 512 MiB of expanded tar data
per archive, with each DESCRIPTION limited to 1 MiB. Gzip checksums are verified. No package code
is executed and no archive files are extracted to disk.

Rebuild, upload, and delete acquire a cooperative writer lock at `.rrepo/write-lock`
before scanning. Acquisition atomically creates the object only if absent,
storing a unique UUID for that invocation. Contention waits indefinitely with
full jitter and exponential backoff (initial ceiling 100 ms, capped at 5 seconds);
Ctrl-C or SIGTERM cancels the command. Authorization and other non-conflict
errors are returned after the SDK's own retry policy.

Normal completion and validation/read failures release the acquired lock using
its original ETag. Cancellation, a crash, or a failed publication request can
leave a lock behind; there is no expiry or automatic takeover. Stop the previous
writer and ensure it has no outstanding writes, then use `rrepo-server unlock`
and rerun rebuilding. No writer ID argument is required. Unlock removes the
inspected lock conditionally so it cannot delete a replacement created in the
meantime. Running it with no lock is harmless.

HTTP reads never acquire or inspect the writer lock. Pause external mutations
while running writer commands. Each
DESCRIPTION or index is a separate publication, with no multi-object transaction.
The two index formats can temporarily disagree, and interrupted publication
requires another rebuild after manual lock recovery.

Upload one explicit package archive, or open the interactive multi-file form
(storage configuration uses the same flags/environment as the server):

```sh
rrepo-server upload package_1.0.tar.gz
rrepo-server upload package_1.0.zip
rrepo-server upload azidentity_1.2.0_R_x86_64-pc-linux-gnu.tar.gz --linux-distro noble
rrepo-server upload package_1.0.tar.gz --force
# Select multiple archives, then answer missing target details for each file:
rrepo-server upload

rrepo-server delete package 1.0
rrepo-server delete
```

An explicit upload accepts exactly one file. For CI, invoke it once per artifact;
pass the Linux distro from the build matrix when uploading a Linux binary.
Files can live anywhere: local parent directories never determine the target.
Keep separate CI artifact directories when equal filenames would otherwise
overwrite each other. Upload takes actual package archives, not outer ZIP bundles
containing them or directories. A wildcard expanding to multiple files is rejected;
use a shell loop for noninteractive uploads of several files.

Each input is inspected before acquiring the writer lock. DESCRIPTION supplies
package/version and, when present, the Built R series and platform triplet.
Windows ZIP and macOS TGZ formats also identify their target families. Known
Darwin 20/23 triplets map to the existing Big Sur/Sonoma repository labels;
other macOS labels need an explicit `--platform`. Linux distribution cannot be
inferred from its triplet: supply `--linux-distro noble`, or answer the distro
prompt. The archive's architecture is appended to that label, producing a
repository platform such as `noble-x86_64`. This must match the client's binary
package type (for example `linux.binary.noble-x86_64`). Linux binaries must
include their architecture in DESCRIPTION's Built triplet.

Linux uploads support Ubuntu 26.04 LTS (`resolute`), 24.04 LTS (`noble`), and
22.04 LTS (`jammy`). The native Cliclack select lists them newest first with
Noble selected by default. There is no custom distro entry. Noninteractive
uploads still require `--linux-distro` with one of these three values.
The server does not verify distro or system-library compatibility. Our Linux
client end-to-end coverage is Ubuntu Noble x86_64.

`--kind source|windows|macos|linux`, `--platform`, `--linux-distro`, and `--r-series`
require an explicit file and apply only to it. Kind is an enum, R series is typed,
and platform/distro labels remain strings. Supplied values fill missing information
but conflicting detected values are errors; R-series compatibility is never
inferred across series. `--platform` is macOS-only and `--linux-distro` is Linux-only.
Sources have neither a binary platform nor R series, and Windows has a fixed
x86_64 platform.

Fully specified commands do not prompt. Bare `upload` requires a terminal and
opens Cliclack's searchable multiselect with `.tar.gz`, `.tgz`, and `.zip` files
from the current directory tree, with no depth limit. Build/output
directories and Git-ignored files are included; hidden directories and directory
symlinks are not traversed. Paths are sorted, with nothing selected initially:
type to filter, Space to select, and Enter to continue. There is no manual path
entry in this form. If no archives are found, run from a directory containing
archives or supply one explicitly with `upload <file>`. The form then asks explicitly
whether to allow replacement. Missing metadata is requested
separately for each file; answers do not carry over to another archive. All files
are resolved before any publication. An explicit file with missing metadata also
prompts when stdin and stderr are terminals. Noninteractive commands report
missing information through miette instead of waiting for input.

Interactive uploads, rebuilds, and deletions use native Cliclack multiprogress. Each archive
has one line whose status changes as it is processed. Full rebuilds
show measured download bytes, then switch the same line to a spinner for
extraction, DESCRIPTION comparison, and optional replacement. Uploads use one
spinner through extraction, validation, archive upload, and DESCRIPTION saving.
Each target has one index bar; ordinary rebuilds use that same line while reading
saved descriptions and publishing indexes. There is no overall progress bar.
A temporary setup spinner covers connection, lock waiting, and inventory, then
clears before artifact work begins. Group timers start after input prompts.
Delete shows each archive and DESCRIPTION removal on one changing line, with
target index bars. Deletions remain sequential. Commands
finish their progress groups and close the form on success, error, or cancellation.
Noninteractive runs retain plain logs; set `RUST_LOG` explicitly when you need
diagnostic logs in a terminal.

For Docker, mount local archives and use container paths; interactive forms also
require `docker run -it`.

An existing destination fails with a miette diagnostic unless `--force` was
supplied or replacement was explicitly enabled in the form. Duplicate destinations
within one batch are rejected. Only one archive is buffered at a time; upload
re-reads each local file after preparation and validates its identity again.
It writes the archive and DESCRIPTION, then regenerates each affected target's
PACKAGES and PACKAGES.gz once from saved sidecars. Other archives are not
re-extracted, and other targets' indexes are not rewritten.

Delete takes a package name and version, or offers Cliclack's searchable multiselect
when invoked without arguments in a terminal. Type to filter, Space to select
package/version pairs, and Enter to delete the selected versions; nothing is
selected initially. It removes each selected version's
source and every binary build across platforms and R series, along with their
DESCRIPTION sidecars. Other package names and versions are retained. Version
matching uses the metadata crate's version equality.

The entire selection shares one writer lock. Matching archives are discovered
while holding that lock. Each affected
target's indexes are refreshed once, including empty indexes after deleting the
last package. An absent package version is a successful no-op.

These are direct storage CLI operations; HTTP remains read-only. Batch writes
are not transactional. A failure once publication begins retains the lock and
reports that changes may be partial. Stop the writer, clear the lock, and use
`rebuild --full` to recover derived data before retrying. Rebuild now covers source
and binary targets, and treats their stored target paths as authoritative.

The Azure CLI image test covers single-file uploads, replacement, deletion, and index
updates. Interactive terminal prompts remain outside automated coverage. The
renv test seeds storage directly and exercises full rebuilding, source and binary
index generation, and package installation through HTTP.

HTTP upload/delete APIs, latest-only indexes, Entra HTTP authentication, automated
image publishing, and Terraform modules remain future work.

## Docker images

One multistage `Dockerfile` builds the release binary once for both Bake targets:

| Target | Local tag | Purpose |
| --- | --- | --- |
| `runtime` | `rrepo-server:dev` | Non-root, shell-free distroless image; binary entrypoint with `serve` as the default command |
| `ci` | `rrepo-server:dev-ci` | Ubuntu 24.04 with the same binary on PATH, certificates, and runtime libraries; defaults to Bash with no entrypoint |

The CI image retains Ubuntu's default root user so jobs can install their own
tools. It does not preinstall R, Git, GitHub CLI, or a release toolchain. Invoke
`rrepo-server` explicitly in CI job commands. The runtime image runs as UID/GID
65532 and needs read access to any mounted archives or credential files.

Build and load both images for the current builder platform:

```sh
docker buildx bake --load
# Or build just one:
docker buildx bake runtime --load
# Change local tags:
IMAGE=rrepo-server TAG=preview docker buildx bake --load
```

Bake does not push images by default. The shared build stage uses BuildKit cache
mounts for Cargo downloads and compilation; test archives and host credentials
are excluded from the build context. Builds use the lockfile. Rust's version and
parallelism can be overridden with Bake, for example
`--set '*.args.CARGO_BUILD_JOBS=4'`. Additional target platforms can be selected
with `--set '*.platforms=linux/amd64,linux/arm64'` on a builder supporting them;
compilation runs inside each target platform, without a separate cross toolchain.

Both images default the server listener to `0.0.0.0:8080`. Storage configuration
is still explicit. For an Azure deployment with managed identity:

```sh
docker run --rm -p 8080:8080 \
  -e RREPO_STORAGE=azure \
  -e RREPO_BUCKET=packages \
  -e RREPO_AZURE_STORAGE_ACCOUNT=yourstorageaccount \
  rrepo-server:dev
```

The container must have access to its host/platform's managed identity endpoint;
the image itself does not supply an identity. For S3, use the normal AWS SDK
credential chain and provide its region and credentials through the runtime
environment or mounted configuration. Do not put credentials in the image.

Use the same runtime image for maintenance or uploads. This example assumes
`storage.env` contains the storage settings and any SDK environment configuration:

```sh
docker run --rm --env-file storage.env \
  --mount "type=bind,source=$PWD/packages,target=/packages,readonly" \
  rrepo-server:dev upload /packages/package_1.0.tar.gz

docker run --rm --env-file storage.env rrepo-server:dev delete package 1.0

# Interactive archive picker; paths refer to files inside the container:
docker run --rm -it --env-file storage.env \
  --mount "type=bind,source=$PWD/packages,target=/packages,readonly" \
  rrepo-server:dev upload

# The CI image runs arbitrary job commands:
docker run --rm rrepo-server:dev-ci bash -lc 'rrepo-server --help'
```

On Windows with Docker Desktop, use Linux containers and bind a Windows directory
to `/packages`; arguments to the binary still use container paths. In PowerShell,
for example, use `--mount "type=bind,source=C:\packages,target=/packages,readonly"`.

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
