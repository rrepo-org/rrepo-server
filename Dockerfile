# syntax=docker/dockerfile:1

ARG RUST_VERSION=1.98

FROM rust:${RUST_VERSION}-slim-bookworm AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential cmake pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /workspace
COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/

ARG TARGETARCH
ARG CARGO_BUILD_JOBS=2
# Bundle liblzma so the final images need only the standard C runtime libraries.
ENV LZMA_API_STATIC=1 \
    CARGO_PROFILE_RELEASE_STRIP=symbols
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=rrepo-target-${TARGETARCH},target=/workspace/target,sharing=locked \
    cargo build --locked --release --package rrepo-server --bin rrepo-server \
    && install -D target/release/rrepo-server /out/rrepo-server

FROM ubuntu:24.04 AS ci
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libgcc-s1 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/rrepo-server /usr/local/bin/rrepo-server
COPY LICENSE /usr/share/doc/rrepo-server/LICENSE
COPY crates/r-archive/LICENSE /usr/share/doc/rrepo-server/r-archive-LICENSE
ENV RREPO_LISTEN=0.0.0.0:8080
EXPOSE 8080
# No entrypoint: use this as a job container and install your own tools.
CMD ["bash"]

FROM gcr.io/distroless/cc-debian12:nonroot AS runtime
COPY --from=build /out/rrepo-server /usr/local/bin/rrepo-server
COPY LICENSE /usr/share/doc/rrepo-server/LICENSE
COPY crates/r-archive/LICENSE /usr/share/doc/rrepo-server/r-archive-LICENSE
ENV RREPO_LISTEN=0.0.0.0:8080
EXPOSE 8080
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/rrepo-server"]
CMD ["serve"]
