# rrepo-server

Publish your team's R packages to your own object storage and install them through
standard R repository URLs. `rrepo-server` manages source and binary archives,
generates CRAN-style indexes, and optionally serves them over HTTP.

Use it from your terminal to publish a package, or from CI to publish the outputs
of your build matrix. Uploads and deletes connect directly to storage: a running
server is only needed if you want to use its HTTP frontend.

Azure Blob Storage is the primary backend. **S3 support is experimental and tested
on a best-effort basis.** This is a self-hosted tool in the RPX/Rrepo ecosystem,
separate from the managed Rrepo product.

## Install

Native binaries support macOS Intel/Apple Silicon, Linux x86_64/ARM64, and Windows
x64. Download an archive from [Releases](https://github.com/rrepo-org/rrepo-server/releases),
or use an installer:

> The first release, 0.1.0, is being prepared. These installers and published images
> become available when it is released. To try the checkout now, see
> [building locally](CONTRIBUTING.md#build-locally).

macOS and Linux:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/rrepo-org/rrepo-server/releases/latest/download/rrepo-server-installer.sh | sh
```

Windows PowerShell:

```powershell
irm https://github.com/rrepo-org/rrepo-server/releases/latest/download/rrepo-server-installer.ps1 | iex
```

The installers also install `rrepo-server-update`. Run it to update to the latest
release. Docker users update by pulling a newer image instead.

```sh
rrepo-server --help
rrepo-server-update
```

## Publish your first package

You need an existing Azure storage account and blob container. The CLI does not
provision storage. Your identity needs **Storage Blob Data Contributor** access to
the container for uploads, deletions, and rebuilding. A serving identity only
needs **Storage Blob Data Reader** access.

For local use, install [Azure CLI](https://learn.microsoft.com/cli/azure/install-azure-cli),
sign in, and open the upload form from a directory containing your built packages:

```sh
az login
rrepo-server upload
```

Choose **New connection**, enter the storage account and container, then select
archives. The picker searches the current directory and its subdirectories for
`.tar.gz`, `.tgz`, and `.zip` files, including build directories. Type to filter,
press Space to select, and Enter to continue. Hidden directories and directory
symlinks are skipped.

The form remembers successful repository connections locally, without credentials.
Later commands offer those connections again. To upload a file outside the current
tree, provide its path explicitly:

```sh
rrepo-server upload /path/to/mypackage_1.0.0.tar.gz
```

Upload extracts the package's DESCRIPTION and updates the affected indexes.
Existing files are not replaced unless you pass `--force` or enable replacement
in the form.

### Source and binary packages

Upload actual R package archives, not ZIP bundles containing release artifacts.
Package name and version come from DESCRIPTION. Binary metadata identifies the
R series and platform where available; missing information is requested in the
form, or reported as an error in noninteractive use.

| Archive | Target selection |
| --- | --- |
| Source `.tar.gz` | Inferred from the package |
| Windows `.zip` | Windows x86_64; R series from binary metadata |
| macOS `.tgz` | Platform and R series from binary metadata; use `--platform` for an unrecognized platform |
| Linux binary `.tar.gz` | Architecture and R series from binary metadata; Ubuntu release must be supplied |

Linux uploads support Ubuntu **26.04 LTS (`resolute`)**, **24.04 LTS (`noble`)**, and
**22.04 LTS (`jammy`)**. The interactive form defaults to Noble. In CI, pass the
release used to build the package:

```sh
rrepo-server upload mypackage_1.0.0_R_x86_64-pc-linux-gnu.tar.gz --linux-distro noble
```

The archive does not identify its Ubuntu release, and local directory names are
never used to guess it. The resulting label, such as `noble-x86_64`, must match
the R client's binary package type. This labels the build; it does not verify its
system-library compatibility.

Explicit target options (`--kind`, `--platform`, `--linux-distro`, `--r-series`)
must agree with detected metadata. Run `rrepo-server upload --help` for details.

## Publish from CI

An explicit upload accepts **one file per command**. Multiple-file selection is
available through the interactive form only. In CI, invoke upload once per build
artifact and provide complete connection settings:

```sh
export RREPO_STORAGE=azure
export RREPO_AZURE_STORAGE_ACCOUNT=mystorageaccount
export RREPO_BUCKET=packages

rrepo-server upload dist/mypackage_1.0.0.tar.gz
rrepo-server upload dist/mypackage_1.0.0.zip
rrepo-server upload linux/mypackage_1.0.0_R_x86_64-pc-linux-gnu.tar.gz --linux-distro noble
```

Use your CI matrix's Ubuntu release for Linux builds, and keep artifacts with
identical filenames in separate directories. Passing a wildcard that expands to
multiple files is rejected; use a shell loop if needed. Missing metadata fails
before publishing, rather than waiting for terminal input.

### Authentication and connection settings

Azure authentication tries managed identity, then Azure CLI. On Azure, give the
workload a managed identity and storage permissions. Locally, use `az login`.
To select one explicitly, set `AZURE_TOKEN_CREDENTIALS=AzureCliCredential` or
`AZURE_TOKEN_CREDENTIALS=ManagedIdentityCredential`. Storage permission failures
do not cause a switch to another identity.

| Setting | Flag | Environment variable |
| --- | --- | --- |
| Provider | `--storage azure\|s3` | `RREPO_STORAGE` |
| Blob container or S3 bucket | `--bucket` | `RREPO_BUCKET` |
| Azure storage account | `--azure-storage-account` | `RREPO_AZURE_STORAGE_ACCOUNT` |
| Custom service endpoint | `--endpoint` | `RREPO_ENDPOINT` |
| Concurrency, default 8 | `--storage-concurrency` | `RREPO_STORAGE_CONCURRENCY` |

Flags go **after the command**. If you provide any connection settings through
flags or environment variables, provide the full connection: the form will not
fill in the remaining fields. Noninteractive commands and `serve` always need
explicit configuration; they do not choose a saved connection.

S3 uses the AWS SDK's credential and region configuration, including profiles and
workload credentials:

```sh
AWS_PROFILE=development AWS_REGION=eu-central-1 \
  rrepo-server upload mypackage_1.0.0.tar.gz --storage s3 --bucket my-r-packages
```

## Make the repository available to R

R and renv need an **HTTP repository URL**, not a storage account name. If your
storage already has an HTTP frontend that serves the stored paths, use that URL.
Otherwise, start the optional server using the same connection settings:

```sh
rrepo-server serve --storage azure --azure-storage-account mystorageaccount --bucket packages
```

This listens on `http://127.0.0.1:8080`. Use `--listen 0.0.0.0:8080` when the server
must be reachable outside the host. It serves existing archives and indexes;
startup does not rebuild them. `/healthz` is available for health checks.

**HTTP serving is read-only and has no built-in authentication or TLS.** For a
private repository, put it behind an HTTPS frontend with access control. The
server's storage identity does not authenticate R clients.

Configure the repository root in R, keeping CRAN for dependencies you do not host:

```r
options(repos = c(
  Rrepo = "http://127.0.0.1:8080",
  CRAN = "https://cloud.r-project.org"
))
install.packages("mypackage")
# In a project using renv:
renv::install("mypackage")
```

Use your deployed HTTPS URL for other machines. You can save the repository
setting in your project's `.Rprofile`.

### Linux binaries with R 4.6+

For Ubuntu Noble x86_64, set this in `.Renviron` **before starting R**:

```text
R_PLATFORM_PKGTYPE=linux.binary.noble-x86_64
```

Keep the same repository root and enable binary preference with source fallback:

```r
options(pkgType = "both")
install.packages("mypackage")
# Or:
renv::install("mypackage", type = "both")
```

On R 4.6, R selects `/bin/linux/noble-x86_64/contrib/4.6` for matching binaries and
`/src/contrib` for sources. The indexes remain separate. Use a label matching the
client's Ubuntu release and architecture; Ubuntu Noble x86_64 with renv is covered
by the end-to-end test. Older R versions can use the source repository.

Windows and macOS use their normal CRAN contribution paths. Source builds may
require compilers and system libraries on the client; this tool does not build
packages or install those dependencies for you.

## Delete, rebuild, and recover

| Command | Purpose |
| --- | --- |
| `delete mypackage 1.0.0` | Remove that version's source and **all its binaries**, then refresh affected indexes |
| `delete` | Interactively select package versions to remove |
| `rebuild` | Regenerate indexes from saved DESCRIPTION files |
| `rebuild --full` | Re-extract DESCRIPTION files from archives, repair them, and regenerate indexes |
| `lock` | Inspect the repository's writer lock |
| `unlock` | Clear the lock after its previous writer has stopped |

Prefix each command with `rrepo-server`. Use `rebuild --full` after copying package
archives directly into storage. Ordinary uploads and deletes already update
their affected indexes, so they do not need a separate rebuild.

Archives live at their CRAN paths, alongside derived `<archive-stem>.DESCRIPTION`,
`PACKAGES`, and `PACKAGES.gz` files. Archives and their paths are authoritative;
the descriptions and indexes can be rebuilt. Every stored version remains in its
target index; there is no automatic version retention or move into `Archive/`.

Writers share a cooperative lock and wait for one another. Reads continue during
writes. Changes are **not transactional**: an interrupted operation can leave
partial updates and a lock. Stop the previous writer before recovery:

```sh
rrepo-server lock
rrepo-server unlock
rrepo-server rebuild --full
```

Do not unlock a running writer. External tools that modify storage do not honor
this lock. Rebuilding repairs derived files; it cannot restore a deleted archive.
Use storage backups or versioning if you need that recovery option.

## Docker

Two images contain the same CLI and support Linux amd64/arm64:

| Image | Use |
| --- | --- |
| `ghcr.io/rrepo-org/rrepo-server:0.1.0` | Minimal, non-root runtime; starts `serve` by default |
| `ghcr.io/rrepo-org/rrepo-server:0.1.0-ci` | Ubuntu with Bash and apt; run `rrepo-server` explicitly in your job |

The CI image lets you install your own tools. Neither image includes R, Azure CLI,
or release tooling. Azure CLI authentication on your host is not automatically
available inside Docker; use an identity accessible inside the container, or
install and sign in to Azure CLI in a derived CI image. For local `az login` use,
the native binary is the simplest option.

For a deployment with an accessible managed identity, put the storage settings in
`storage.env` and run:

```sh
docker run --rm --env-file storage.env -p 8080:8080 \
  ghcr.io/rrepo-org/rrepo-server:0.1.0
```

To upload local archives, mount their directory. Interactive selection also needs
`-it` and a working directory containing those files:

```sh
docker run --rm -it --env-file storage.env \
  --mount "type=bind,source=$PWD/packages,target=/packages,readonly" \
  --workdir /packages \
  ghcr.io/rrepo-org/rrepo-server:0.1.0 upload
```

With Docker Desktop on Windows, use Linux containers and mount your Windows folder
at `/packages`; paths passed to the CLI are container paths. The runtime runs as
UID/GID 65532 and needs read access to mounted files.

## Help and contributing

Run `rrepo-server <command> --help` for all command options. Set `RUST_LOG=debug`
when troubleshooting. Build instructions, tests, and contributor information are
in [CONTRIBUTING.md](CONTRIBUTING.md).

MIT licensed; see [LICENSE](LICENSE). Vendored archive code retains its
[upstream license](crates/r-archive/LICENSE).
