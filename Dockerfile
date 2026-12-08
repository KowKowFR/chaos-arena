# One Dockerfile for the six Rust binaries of the workspace: gateway, tasks,
# notifier, referee, agents and eval. The build argument BIN chooses the binary:
#
#   docker build --build-arg BIN=notifier --tag chaos-arena-notifier .
#
# Stages:
#   chef     Rust toolchain and cargo-chef, shared by the stages below
#   planner  reduces the workspace to recipe.json (manifests and Cargo.lock)
#   deps     compiles every dependency of the workspace; the same layer for the
#            six images, rebuilt only when Cargo.lock or a manifest changes
#   builder  compiles the binary named by BIN
#   runtime  distroless image with glibc, the CA certificates and the binary
#
# The base images are pinned by tag and digest. Dependabot (`docker` ecosystem
# in .github/dependabot.yml) proposes the new tags and digests.
#
# See docs/container-images.md for the build arguments and the run contract.

# Only the prebuilt cargo-chef binary is taken from this image.
FROM lukemathwalker/cargo-chef:0.1.78-rust-1.100.1-slim-trixie@sha256:20234e32ce2d4906ec279451b832300355b20557344506d0c638086b63a83ebb AS cargo-chef

# The compiler is the one of this image: rust-toolchain.toml asks for `stable`
# and is kept out of the build (.dockerignore), and RUSTUP_TOOLCHAIN makes
# rustup use the installed toolchain even if the file reaches the build.
# The image ships gcc, which is all the C code of the dependencies needs.
FROM rust:1.100.1-slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578 AS chef
ENV RUSTUP_TOOLCHAIN=${RUST_VERSION} \
    CARGO_PROFILE_RELEASE_STRIP=symbols
COPY --from=cargo-chef /usr/local/cargo/bin/cargo-chef /usr/local/cargo/bin/cargo-chef
WORKDIR /build

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# No build argument is used up to here, so the six images share this layer.
FROM chef AS deps
COPY --from=planner /build/recipe.json recipe.json
RUN cargo chef cook --release --locked --workspace --recipe-path recipe.json

# `--workspace` keeps the feature set of the dependencies identical to the one
# compiled in `deps`, so only the crates of the workspace are compiled here.
FROM deps AS builder
COPY . .
ARG BIN
RUN : "${BIN:?set the build argument BIN to gateway, tasks, notifier, referee, agents or eval}" \
    && cargo build --release --locked --workspace --bin "${BIN}"

# glibc, libgcc and the CA certificates; no shell and no package manager.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:46bae1955087b0be4992274c775bbc94896c664fad4a45c0ab0cbbb6d4cf47ea AS runtime
ARG BIN
COPY --from=builder /build/target/release/${BIN} /usr/local/bin/service

# Stamped by the release workflow; they never invalidate a compiled layer.
ARG SOURCE=https://github.com/kowkowfr/chaos-arena
ARG REVISION=unknown
LABEL org.opencontainers.image.title="${BIN}" \
      org.opencontainers.image.source="${SOURCE}" \
      org.opencontainers.image.revision="${REVISION}"

# Numeric, so that Kubernetes can verify `runAsNonRoot`.
USER 65532:65532
# Default port of LISTEN_ADDR (0.0.0.0:8080).
EXPOSE 8080
# The binary is PID 1 and receives SIGTERM itself.
ENTRYPOINT ["/usr/local/bin/service"]
