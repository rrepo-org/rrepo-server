# Releasing rrepo-server

The first release is `v0.1.0`. Preparing this workflow does not create that tag or
publish artifacts. The executable, Cargo package, GitHub repository, and image
remain named `rrepo-server`. This is the repository-management CLI and optional
HTTP server in the RPX/Rrepo ecosystem, separate from the managed Rrepo product.

## Release outputs

Cargo Dist builds native binaries for macOS Intel/Apple Silicon, Linux x86_64/ARM64,
and Windows x64, with shell and PowerShell installers and SHA-256 checksums.
Windows executables and the PowerShell installer use Azure Artifact Signing.
GitHub attestations cover the final release artifacts. Apple Developer ID signing
and notarization are not configured.

Docker Bake publishes both targets to the GitHub Container Registry package
associated with this repository:

| Image | Purpose |
| --- | --- |
| `ghcr.io/rrepo-org/rrepo-server:0.1.0` | Minimal, non-root server; defaults to `serve` |
| `ghcr.io/rrepo-org/rrepo-server:0.1.0-ci` | Ubuntu CI environment with the CLI, shell, and apt |

Both images support `linux/amd64` and `linux/arm64`. Bake shares their build stage.
Published images include provenance, an SBOM, and GitHub build attestations.
Stable releases update `latest` and `latest-ci` after both images are published
and attested. Prereleases receive only their versioned tags. The GitHub Release
is announced after image publication succeeds; a failed release can still leave
versioned images in GHCR, so inspect the run before retrying.

## Signing and permissions

The existing Azure signing account `rpx-signing-account` and certificate profile
`rpx-public-trust` are reused. The existing signing identity has a separate
federated credential for this repository's `release` environment:

```text
repo:rrepo-org@309211453/rrepo-server@1485983366:environment:release
```

This is the immutable OIDC subject reported by GitHub. Authentication uses GitHub
OIDC, not a stored Azure client secret. Cargo Dist expects `AZURE_CLIENT_ID`,
`AZURE_TENANT_ID`, and `AZURE_SUBSCRIPTION_ID` in the secrets context; they are
configured as environment secrets and are identifiers, not credentials.

The release environment permits only `v*` tags. Only repository administrators can
create those tags, and separate rules prohibit tag updates and deletion. Release
checks additionally require a version tag whose commit is on `main` and has a
successful `CI` check. Pull requests run planning and unsigned validation only.
Third-party workflow actions are pinned to commit SHAs.

Main requires a pull request and resolved review threads, and rejects deletion
and force pushes. No second reviewer is required, so solo maintenance remains
possible. Ruleset definitions are kept in `.github/rulesets/`.

The **Required CI** ruleset is initially disabled: earlier PRs in the bootstrap
stack do not contain this workflow. After the stack is merged and `CI` passes on
main, enable it before tagging:

```sh
RREPO_CI_RULESET_ID=$(gh api repos/rrepo-org/rrepo-server/rulesets \
  --jq '.[] | select(.name == "Required CI") | .id')
jq '.enforcement = "active"' .github/rulesets/main-ci.json \
  | gh api --method PUT "repos/rrepo-org/rrepo-server/rulesets/$RREPO_CI_RULESET_ID" --input -
```

The rule then requires the `CI` check from GitHub Actions and an up-to-date branch.

## Cut a release

1. Merge the reviewed stack into main and wait for CI to pass. Activate the CI
   ruleset above when bootstrapping the repository.
2. Verify the crate version and changelog. Keep the vendored crate unpublished;
   Cargo Dist distributes only `rrepo-server` and does not publish to crates.io.
3. Check the generated workflow and planned artifacts:

   ```sh
   cargo dist generate --check
   cargo dist plan --tag v0.1.0
   ```

4. From the tested main commit, create and push the release tag:

   ```sh
   git switch main
   git pull --ff-only
   git tag -a v0.1.0 -m 'rrepo-server 0.1.0'
   git push origin v0.1.0
   ```

5. Watch the Release workflow. On the first GHCR publication, set the package's
   visibility to public in its GitHub package settings and verify an anonymous
   pull. GitHub repositories and GHCR packages have separate visibility settings.
6. Verify downloaded artifacts with `gh attestation verify <archive> --repo
   rrepo-org/rrepo-server` and inspect both image manifests.

## Maintain the workflows

Use Cargo Dist **0.33.0**, matching RPX. Version 0.34.0 generated invalid `$/.github/`
paths for this configuration's reusable workflows during setup. Upgrade only
after generation and Actionlint pass; do not hand-edit `release.yml`.

Edit `dist-workspace.toml`, `.github/build-setup.yml`, and the custom reusable
workflows, then run `cargo dist generate`. Action pins for generated steps live
in `[dist.github-action-commits]`. Rust is pinned in `rust-toolchain.toml`; keep
the Dockerfile's builder version aligned when upgrading it.

The release profile and Docker build bundle liblzma. Release archives and images
include the project MIT license and the vendored archive crate's license.
