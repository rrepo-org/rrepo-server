# Pinned source-package fixtures

These are unmodified R source-package release assets from finccam:

- `sentry.sdk` 0.1.1 from `finccam/sentry-sdk-r`.
- `isocurrencies` 0.1.0 from `finccam/iso-currencies-r`.
- `azidentity` 1.1.0 and 1.2.0 from `finccam/azure-identity-r`.

`manifest.json` records exact download URLs, sizes, and SHA-256 digests, verified
against GitHub's published release-asset digests when downloaded. The integration
test checks the digests before seeding Azurite. Tests never download these files.

The original DESCRIPTION, LICENSE, and any bundled third-party notices remain
inside each archive unchanged. These packages retain their upstream licensing;
they are test data, not code linked into the server. Azure Identity's archives
include vendored Rust sources, accounting for most of the roughly 46 MB total.

To update fixtures deliberately, download the named R package release assets,
verify their published hashes, update the manifest, and adjust the expected
package/version records in the integration test. GitHub's automatic repository
source snapshots are not substitutes for these built R source-package archives.
