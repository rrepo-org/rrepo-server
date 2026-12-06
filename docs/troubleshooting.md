# Connections and troubleshooting

## Authentication

For local Azure use, run `az login` with the identity that has access to your
storage container. On Azure, enable managed identity and give it storage access.
The CLI can use either; credentials are not saved with recent connections.

To select one explicitly:

```sh
export AZURE_TOKEN_CREDENTIALS=AzureCliCredential
# Or, for an Azure workload:
export AZURE_TOKEN_CREDENTIALS=ManagedIdentityCredential
```

The server needs **Storage Blob Data Reader** access. Upload, delete, rebuild,
and unlock need **Storage Blob Data Contributor** access. Signing in successfully
does not grant these permissions. For a 403 response, check the selected identity's
data access to the intended container; a storage permission error does not cause
the CLI to switch identities.

Azure CLI must be installed and signed in wherever the command runs. A host login
is not automatically available inside a [Docker container](docker.md).

S3 uses standard AWS credentials and region settings, including profiles and
workload credentials:

```sh
AWS_PROFILE=development AWS_REGION=eu-central-1 \
  rrepo-server upload mypackage_1.0.0.tar.gz --storage s3 --bucket my-r-packages
```

S3 support is experimental. In particular, its stale-lock release protection is
not covered by the current emulator tests.

## Connection settings

With no connection flags or environment variables, interactive maintenance
commands offer saved connections or a new connection form. Saved connections
contain account, bucket, and endpoint settings, not credentials.

If you supply any connection settings, supply the whole connection. The form does
not fill in a partly specified connection. CI and `serve` require explicit settings
and do not select a saved connection.

| Setting | Flag | Environment variable |
| --- | --- | --- |
| Provider | `--storage azure\|s3` | `RREPO_STORAGE` |
| Container or bucket | `--bucket` | `RREPO_BUCKET` |
| Azure storage account | `--azure-storage-account` | `RREPO_AZURE_STORAGE_ACCOUNT` |
| Custom service URL | `--endpoint` | `RREPO_ENDPOINT` |
| Additional Azure CA certificate | `--azure-ca-cert` | `RREPO_AZURE_CA_CERT` |
| S3 path-style addressing | `--s3-force-path-style` | `RREPO_S3_FORCE_PATH_STYLE` |

Flags go after the command. For example:

```sh
rrepo-server rebuild --storage azure --azure-storage-account mystorageaccount --bucket packages
```

## Upload selection or target errors

- **The picker finds no packages:** run from a directory containing your package
  archives, or pass one file path explicitly. The picker searches subdirectories,
  including build output, but skips hidden directories and directory symlinks.
- **A CI upload asks for more information:** pass the missing option shown in the
  error. For Ubuntu binaries, `--linux-distro` accepts `resolute`, `noble`, or `jammy`.
- **An upload reports conflicting metadata:** check that the supplied target
  matches the build you are uploading. Do not relabel a binary to bypass the check.
- **An artifact already exists:** use `--force` only if you intend to replace it.
- **Several file arguments are rejected:** explicit uploads take one file. Use
  one invocation per CI artifact, or use the interactive multi-file form.

## A package is missing from R

Check that R can reach the repository URL and that its credentials, if required,
are configured for the HTTP frontend. Storage credentials used to publish packages
do not automatically authenticate R downloads.

If packages were copied directly to storage, they must follow CRAN contribution
paths. Source packages belong under `src/contrib/`; binary paths depend on the
platform and R series. Use upload when you want the tool to place them for you.
See [hosting](hosting.md) for client paths and Linux binary selection.

Regenerate the catalog after direct storage changes, then retry installation:

```sh
rrepo-server rebuild --full
```

Running a full rebuild again is safe. It repairs descriptions and indexes from
stored archives; it does not replace the package archives. Ordinary `rebuild`
uses saved descriptions and reports an error if one is missing or invalid.

## A writer is waiting or an operation was interrupted

Only one writer operates on a repository at a time; other writers wait. Reads
continue. Writes are not transactional, so an interrupted operation may leave
partial updates and a lock.

Inspect the lock. **Stop its previous writer before clearing it**, then repair
the repository indexes:

```sh
rrepo-server lock
rrepo-server unlock
rrepo-server rebuild --full
```

Do not unlock a writer that is still running. Direct changes made by other tools
do not honor the lock. A rebuild cannot recover deleted package archives; use
storage backups or versioning for that.

## Resource use and diagnostics

Upload, rebuild, delete, and serve accept `--storage-concurrency`, defaulting to
8. Lower it if you need to reduce simultaneous work and memory use. Package
archives are limited to 256 MiB compressed; oversized or malformed archives
produce an error.

Set `RUST_LOG=debug` for diagnostic logs. Review logs before sharing them because
they may include repository names, endpoints, and local paths.
