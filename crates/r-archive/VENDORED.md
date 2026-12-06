# Vendored archive handling

Source: https://github.com/rrepo-org/r-package-installer
Revision: `c312b84ab8ea4a3bcb30ebf7c8cf8bfb2481f001`
Upstream package version: 0.2.0
License: MIT; the upstream notice is preserved in LICENSE.

Imported files:
- `src/archive.rs`
- `src/archive/tar_compat.rs`
- Archive-related types and defaults from `src/model.rs`
- Archive errors and I/O context from `src/error.rs`

Local changes:
- Expose and document `extract_binary` through this standalone crate.
- Retain only supporting types and error variants used by archive extraction.
- Add a library entry point; create the package with `cargo new` and configure
  dependencies with `cargo add`.
- Preserve the upstream inline tests.
- Enable workspace Clippy pedantic checks. Apply literal/clone cleanups,
  checked read-size conversions, extraction error documentation, and move
  link validation into a helper without changing its checks.

- Add `src/archive/description.rs`, a local bounded in-memory source DESCRIPTION
  reader that reuses the vendored tar link-size adapter. No upstream extraction
  logic was changed for this API.
- Extend that reader with `package_description` for gzip tar and ZIP binaries.
  ZIP metadata reads are bounded and do not extract package contents to disk.

The original file-based extraction behavior and tar link-size compatibility are
preserved. Only the expected package name is checked by the archive layer; the
server validates DESCRIPTION identity against the object path.

No installer, package cache, R process invocation, or Git dependency is included.
