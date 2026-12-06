# rrepo-server

Local prototype of a bucket-backed R package repository.

The Rust workspace lives in `server/`. It currently contains:
- `r-archive`: archive handling vendored from rrepo-org/r-package-installer.
- `rrepo-server`: an empty library scaffold for the future server.

The vendored archive crate currently extracts downloaded ZIP, gzip tar, and XZ
tar archives to disk. In-memory DESCRIPTION extraction, repository indexing,
HTTP serving, Docker publishing, and Azure Terraform modules are not implemented.

Run the workspace checks with:

```sh
cargo fmt --manifest-path server/Cargo.toml --all --check
cargo test --manifest-path server/Cargo.toml --workspace --locked
cargo clippy --manifest-path server/Cargo.toml --workspace --all-targets --locked -- -D warnings
```

See `server/crates/r-archive/VENDORED.md` for the upstream revision, license,
and local changes.
