# Container images

One [`Dockerfile`](../Dockerfile) builds the six Rust binaries of the workspace: `gateway`, `tasks`, `notifier`, `referee`, `agents` and `eval`. The build argument `BIN` chooses the binary. The release workflow publishes each image as `ghcr.io/kowkowfr/chaos-arena-<binary>` and deploys it: see [release.md](release.md).

## Build and run locally

The commands need Docker with Buildx (Docker Desktop, or Docker Engine 23 or later) and run from the root of the repository. They are the commands of the `images` job of the CI; they have been run there only, not on a developer machine yet.

```sh
# One image.
docker build --build-arg BIN=notifier --tag chaos-arena-notifier .

# The six images. The dependencies are compiled once and shared.
for bin in gateway tasks notifier referee agents eval; do
  docker build --build-arg BIN="$bin" --build-arg REVISION="$(git rev-parse HEAD)" --tag "chaos-arena-$bin" .
done

# Run a service with the restrictions applied in the cluster.
docker run --rm --read-only --cap-drop ALL --security-opt no-new-privileges \
  --publish 127.0.0.1:8080:8080 chaos-arena-notifier

# In another terminal: the service answers 202.
curl --include --header 'content-type: application/json' \
  --data '{"event":"task.created","task":{"id":"7f9c24e8-3b1a-4c5d-9e2f-0a1b2c3d4e5f","title":"hello"}}' \
  http://127.0.0.1:8080/events

# Size of an image and the user it runs as.
docker image inspect --format '{{ .Size }} bytes, user {{ .Config.User }}' chaos-arena-notifier
```

`docker stop` sends SIGTERM to the service, which finishes the requests in flight and exits with code 0.

## Build arguments

| Argument | Default | Purpose |
| --- | --- | --- |
| `BIN` | none, required | Binary to build: `gateway`, `tasks`, `notifier`, `referee`, `agents` or `eval` |
| `REVISION` | `unknown` | Commit, stored in the label `org.opencontainers.image.revision` |
| `SOURCE` | `https://github.com/kowkowfr/chaos-arena` | Repository, stored in the label `org.opencontainers.image.source` |

`REVISION` and `SOURCE` are read in the last stage only: changing them never recompiles anything. No argument carries a secret, and none is needed to build.

## What the image guarantees

| Property | Value |
| --- | --- |
| Entry point | `/usr/local/bin/service`, the binary itself: it is PID 1 and receives SIGTERM. Arguments given to the container go to the binary |
| User | `65532:65532` (`nonroot`), numeric so that `runAsNonRoot: true` can be verified |
| Port | `8080`, the default of `LISTEN_ADDR` (`0.0.0.0:8080`) |
| File system | Nothing is written: `readOnlyRootFilesystem: true` works |
| Content | glibc, libgcc, CA certificates (`/etc/ssl/certs/ca-certificates.crt`), time zone data; no shell, no package manager |
| Labels | `org.opencontainers.image.title` (the binary), `.source`, `.revision` |
| Size | Under 50 MB uncompressed, checked by the CI |

## How it is built

| Stage | Role | Rebuilt when |
| --- | --- | --- |
| `chef` | Official Rust image and the prebuilt `cargo-chef` binary | A base image changes |
| `planner` | `cargo chef prepare`: reduces the workspace to `recipe.json` | Any file of the build context changes (it takes a second) |
| `deps` | `cargo chef cook`: compiles every dependency of the workspace | `Cargo.lock` or a `Cargo.toml` changes |
| `builder` | `cargo build --release --locked --bin $BIN` | A source file changes |
| `runtime` | `gcr.io/distroless/cc-debian13:nonroot` and the binary | The binary changes |

- **One dependency layer for the six images.** No build argument is used before the `builder` stage, so the images share `deps`, locally and in the build cache of the CI (`type=gha`, scope `image-deps`). `docker build --target deps .` builds that layer alone. In a workflow, every build that should reuse it needs `--cache-from type=gha,scope=image-deps`: a cache hit in an earlier step downloads nothing, so it does not serve the next build.
- **glibc, not musl.** The images run the target the test suite runs on (`x86_64-unknown-linux-gnu`), and the C and assembly code of `aws-lc` (TLS of `reqwest`) compiles with the gcc of the Rust image, with no extra package. A static musl build would make each image about 25 MB smaller, but needs a musl C toolchain with kernel headers for `aws-lc` and replaces the allocator of glibc by a slower one. Rust binaries link `libgcc_s` dynamically, hence the `cc` variant of distroless.
- **Stripped binaries.** `CARGO_PROFILE_RELEASE_STRIP=symbols` is set in the Dockerfile, so the release profile of `Cargo.toml` is untouched.
- **Build context.** [`.dockerignore`](../.dockerignore) excludes everything except `Cargo.toml`, `Cargo.lock`, `crates/`, `migrations/` and `.cargo/`. A new top-level folder read at compile time must be added there.
- **Compiler.** The builder image sets the Rust version. `rust-toolchain.toml` (`stable`) is not part of the build, so nothing is downloaded by `rustup`.

## Updates

The three base images are pinned by tag and digest in the `Dockerfile`. Dependabot (`docker` ecosystem in [`.github/dependabot.yml`](../.github/dependabot.yml)) opens a pull request every week when a tag or a digest moves: a new Rust release, a rebuilt distroless image, a new `cargo-chef`. Such a pull request changes the `Dockerfile`, so the `images` job builds and checks the six images before the merge.

## Checks in the CI

The `images` job of [`ci.yml`](../.github/workflows/ci.yml) runs when the `Dockerfile`, `.dockerignore`, `Cargo.lock`, a `Cargo.toml`, a `build.rs`, `.cargo/` or the workflow changes. A pull request that changes only Rust sources does not run it: the `rust` job compiles and tests that code, and the release workflow builds the image of every service whose code changed ([release.md](release.md)). The job pushes nothing and logs in to no registry. It:

1. builds the `deps` layer with the GitHub Actions cache, then the six images;
2. fails if an image is over 50 MB, has no CA certificates, contains a shell, has a user that is not numeric or is root, or has the wrong entry point or revision label;
3. starts `notifier` with a read-only file system and no capability, expects `202` from `POST /events`, checks that the process runs as user 65532 and that it exits with code 0 within 5 seconds of SIGTERM;
4. starts `gateway` in front of an HTTPS upstream and expects the answer of the upstream, which proves that TLS works with the CA certificates of the image.
