# Changelog

## 0.2.0

- Store Linux binaries under R's default name, `<package>_<version>.tar.xz`, instead
  of the `R CMD INSTALL --build` file name, so clients find them without reading
  the index's `File` field.
- Breaking: Linux binaries stored by 0.1.0 under their build names are no longer
  recognized. Delete them and upload them again.

## 0.1.0

Initial release of rrepo-server, a CLI for managing CRAN repositories in object
storage with optional read-only HTTP serving.

- Azure Blob Storage with managed identity or Azure CLI authentication; experimental S3 support.
- Source and binary uploads, package-version deletion, and incremental or full index rebuilding.
- CRAN contribution paths with derived DESCRIPTION sidecars and PACKAGES indexes.
- Interactive repository selection, saved connections, and native progress displays.
- Bounded concurrent storage operations and a shared writer lock with manual recovery.
- Minimal server and Ubuntu CI container images.
