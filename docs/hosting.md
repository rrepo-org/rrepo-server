# Hosting and R clients

R and renv need an **HTTP repository URL**, not a storage account name.

## Use storage directly

When your bucket or container already serves files over HTTP, point R at its
root URL. Uploads and rebuilds update that same storage; no continuously running
`rrepo-server` process or synchronization job is needed.

For public Azure packages, configure the container for anonymous **blob reads**
and allow anonymous access on the storage account. This is appropriate only for
packages you intend to make public. Follow Azure's
[container access instructions](https://learn.microsoft.com/azure/storage/blobs/anonymous-read-access-configure).
Then use:

```text
https://ACCOUNT.blob.core.windows.net/CONTAINER
```

Keep uploads authenticated with your Azure identity. Anonymous read access does
not grant write access. Storage, request, and transfer charges still apply through
your provider.

## Private repositories

Keep private containers private and expose them through an HTTP frontend that
authenticates your R clients. A successful `az login` for the publishing CLI does
not automatically authenticate downloads made by R or renv. Configure the client
for the authentication method your frontend expects.

The optional server below can read private storage using its own identity, but
does not add HTTP authentication. Deploy it behind HTTPS and access control when
serving private packages.

## Use the optional server

Start the server using the same storage connection settings:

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

## Linux binaries with R 4.6+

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
`/src/contrib` for sources. The indexes remain separate. Linux binaries are stored
as `<package>_<version>.tar.xz`, the name R uses for `linux.binary` package types
when an index entry has no `File` field; upload accepts the `.tar.gz` archives that
`R CMD INSTALL --build` writes and keeps their contents unchanged. Use a label matching the
client's Ubuntu release and architecture; Ubuntu Noble x86_64 with renv is covered
by the end-to-end test. Older R versions can use the source repository.

Windows and macOS use their normal CRAN contribution paths. Source builds may
require compilers and system libraries on the client; this tool does not build
packages or install those dependencies for you.

