# rrepo-server

Manage an R package repository directly in your object storage. Publish packages
from your terminal or CI, regenerate repository indexes, and let colleagues install
packages using R or renv.

Your packages stay in one place. If your storage serves them over HTTP, there is
no application server to keep running or second copy to synchronize. An optional
HTTP server is included when you need one.

Azure Blob Storage is the primary backend; S3 support is experimental. This is a
self-hosted tool in the RPX/Rrepo ecosystem, separate from the managed Rrepo product.

## Install

> Version 0.1.0 is being prepared. Release installers and images become available
> when it is published. Until then, [build from the checkout](CONTRIBUTING.md#build-locally).

macOS or Linux:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/rrepo-org/rrepo-server/releases/latest/download/rrepo-server-installer.sh | sh
```

Windows PowerShell:

```powershell
irm https://github.com/rrepo-org/rrepo-server/releases/latest/download/rrepo-server-installer.ps1 | iex
```

You can also use [Docker](docs/docker.md) or download from
[Releases](https://github.com/rrepo-org/rrepo-server/releases).
To update an installer-based installation, run:

```sh
rrepo-server-update
```

## Publish your first package

Start with an existing Azure storage account and blob container. Your identity
needs **Storage Blob Data Contributor** access to that container. The tool does
not create storage for you.

Install [Azure CLI](https://learn.microsoft.com/cli/azure/install-azure-cli), sign in,
and run this from a directory containing your built R packages:

```sh
az login
rrepo-server upload
```

Choose **New connection**, enter the account and container, then select your
packages. The form asks for any remaining details and remembers the connection
for next time. When the upload completes, the repository indexes are updated too.

To publish one file directly:

```sh
rrepo-server upload mypackage_1.0.0.tar.gz
```

Existing packages are not overwritten unless you pass `--force` or enable
replacement in the form.

## Install a package from your repository

Give users the repository's **HTTP root URL**. For an Azure container configured
for public blob reads, this is `https://ACCOUNT.blob.core.windows.net/CONTAINER`.
Private repositories need an authenticated HTTP setup; see
[hosting and access](docs/hosting.md).

In R, replace the example URL with your repository URL:

```r
options(repos = c(
  Rrepo = "https://ACCOUNT.blob.core.windows.net/CONTAINER",
  CRAN = "https://cloud.r-project.org"
))
install.packages("mypackage")
```

That first successful installation verifies the repository is ready to share.
For a project using renv, use `renv::install("mypackage")` with the same repository
setting. Save it in the project's `.Rprofile` to reuse it.

For Linux binaries, follow the short [R 4.6+ setup](docs/hosting.md#linux-binaries-with-r-46).

## Publish from CI

Configure the connection and give your runner storage access. On Azure, a managed
identity can provide authentication; otherwise Azure CLI must be installed and
signed in within the runner. [Authentication help](docs/troubleshooting.md#authentication)
covers other setups, including S3.

```sh
export RREPO_STORAGE=azure
export RREPO_AZURE_STORAGE_ACCOUNT=mystorageaccount
export RREPO_BUCKET=packages

rrepo-server upload dist/mypackage_1.0.0.tar.gz
```

Run one upload command per artifact in your build matrix. For an Ubuntu binary,
provide the Ubuntu release used by that build:

```sh
rrepo-server upload linux/mypackage_1.0.0.tar.gz --linux-distro noble
```

Multiple-file uploads are available through the interactive form. Noninteractive
commands report missing inputs instead of prompting. See `rrepo-server upload --help`
for the supported target options.

## Maintain the repository

Remove a mistaken version, including its source and all binary builds:

```sh
rrepo-server delete mypackage 1.0.0
```

Run `rrepo-server delete` without arguments to select versions interactively.
Uploads and deletes update their indexes automatically.

For packages already stored at CRAN repository paths, generate or repair the
indexes in place:

```sh
rrepo-server rebuild --full
```

For a routine index refresh, use `rrepo-server rebuild`. Neither command requires
a running server or another copy of the repository. Stored versions are retained
until you delete them; rebuilding does not restore deleted packages.

If an operation fails or waits for a lock, follow
[troubleshooting and recovery](docs/troubleshooting.md).

## More

- [Hosting, private access, and R client setup](docs/hosting.md)
- [Docker images and CI containers](docs/docker.md)
- [Authentication, connection settings, and recovery](docs/troubleshooting.md)
- [Building and contributing](CONTRIBUTING.md)

Run `rrepo-server <command> --help` for command options.

MIT licensed; see [LICENSE](LICENSE). Vendored archive code retains its
[upstream license](crates/r-archive/LICENSE).
