# Container images

One [`Dockerfile`](../Dockerfile) builds the six Rust binaries of the workspace: `gateway`, `tasks`, `notifier`, `referee`, `agents` and `eval`. The build argument `BIN` chooses the binary. The release workflow publishes each image as `ghcr.io/kowkowfr/chaos-arena-<binary>` and deploys it: see [release.md](release.md).

The web UI has an image of its own, `ghcr.io/kowkowfr/chaos-arena-web`, built by [`web/Dockerfile`](../web/Dockerfile): see [The web image](#the-web-image).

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

## The web image

nginx serving the build of `web/`, with `/api/` passed to the referee. [`web/Dockerfile`](../web/Dockerfile) is built from the root of the repository, because the app imports `design/tokens.css`. For this Dockerfile, BuildKit reads [`web/Dockerfile.dockerignore`](../web/Dockerfile.dockerignore) instead of the `.dockerignore` of the root: the context holds `web/` (without `node_modules/` and `dist/`) and `design/tokens.css`, nothing else. The nginx configuration is in [`web/nginx/`](../web/nginx/).

### Build and run locally

The build is the command of the `web-image` job of the CI, which runs the image with the same restrictions; like the commands above, they have not been run on a developer machine yet.

```sh
docker build --file web/Dockerfile --build-arg REVISION="$(git rev-parse HEAD)" --tag chaos-arena-web .

# The restrictions of the cluster, and a referee running on the host (`just dev`).
docker run --rm --read-only --tmpfs /tmp --cap-drop ALL --security-opt no-new-privileges \
  --env REFEREE_URL=http://host.docker.internal:8080 \
  --publish 127.0.0.1:8081:8080 chaos-arena-web
```

The UI is then at `http://127.0.0.1:8081`. nginx looks the host of `REFEREE_URL` up through DNS, never through `/etc/hosts`: `--add-host` does not help. `host.docker.internal` is in the DNS of Docker Desktop; with Docker Engine on Linux, give the address of the host on the bridge network, usually `172.17.0.1`. Without a referee the UI still loads, its screens say that the referee is not reachable, and `/api/` answers 502. For development, the Vite dev server (`just web-dev`) does the same job with hot reload.

The build arguments are `REVISION` and `SOURCE`, as for the Rust images; there is no `BIN`.

### What the image guarantees

| Property | Value |
| --- | --- |
| Entry point | The one of the nginx image, `/docker-entrypoint.sh`: it runs the scripts of `/docker-entrypoint.d/`, among them `40-referee.sh`, then nginx in the foreground as PID 1 |
| Stop | SIGQUIT, the stop signal of the image: nginx stops accepting connections, finishes the requests in flight, closes the live streams still open after 10 s (`worker_shutdown_timeout`) and exits with code 0 |
| User | `101:101` (`nginx`), numeric so that `runAsNonRoot: true` can be verified |
| Port | `8080`, plain HTTP |
| File system | nginx writes only under `/tmp` (pid, temporary files, `/tmp/referee.conf`), which must be writable: an `emptyDir` in the cluster, `--tmpfs /tmp` with docker run. Everything else works read-only |
| `REFEREE_URL` | Where `/api/` goes: `http://<host>:<port>`, without a path (a trailing `/` is dropped). Default: `http://referee.arena-system.svc.cluster.local:8080`, the Service of the referee. A path, another scheme or a character outside a host name and port stops the container at start, with a message |
| DNS | The host of `REFEREE_URL` is looked up when a request needs it, through the DNS servers of `/etc/resolv.conf`, as written (no search domain: give a full name), and kept 10 s. The container starts and serves the UI while the name does not resolve yet, and follows a new address of the referee without a restart |
| Content | nginx 1.31 on Alpine, with BusyBox (the entry point is a shell script), and the build output in `/srv/web`. Nothing of `design/`: `design/reference/` holds mockups that never ship |
| Labels | `org.opencontainers.image.title` (`web`), `.source`, `.revision`, as for the Rust images; `.description`, `.url`, `.version` (the revision) and `.licenses` replace the values the nginx image sets about itself |
| Size | 13.8 MB uncompressed as measured by the CI, 12.8 MB of it nginx and Alpine; the CI fails over 20 MB |

### What each path gets

| Path | Answer |
| --- | --- |
| `/healthz` | `200 ok`, from nginx itself whatever the state of the referee, not logged: for the probes |
| `/api/live` | The live stream of the referee. Each event goes out as soon as it comes in: no buffering, no compression, and the referee is asked for it uncompressed (`Accept-Encoding` is removed). The read timeout is 60 s, four heartbeats; the client gives up on a silent stream after 45 s anyway |
| `/api/…` | Passed to the referee with its path and query as the browser sent them. Its answers, errors included, come back untouched: status, headers and body. nginx answers 502 itself when the referee cannot be reached (5 s at most to resolve, 5 s to connect), which the app reads as "not reachable". Never `index.html` |
| `/assets/…` | The files of the build, whose names hold a hash of their content: `Cache-Control: public, max-age=31536000, immutable`. A missing one is a 404, so a page left open across a release fails to load an old chunk instead of receiving HTML |
| Anything else | The file of the build if one exists, otherwise `index.html`: the routes of the app, unknown paths included (its Not found screen). `Cache-Control: no-cache`, so a release is picked up at the next load. `/agents` is not special: it gets `index.html`, never the referee |

Every answer, the referee's included, carries these headers, and `Server: nginx` without a version:

| Header | Value |
| --- | --- |
| `Content-Security-Policy` | `default-src 'self'; script-src 'self' 'sha256-…'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'` |
| `X-Content-Type-Options` | `nosniff` |
| `X-Frame-Options` | `DENY` |
| `Referrer-Policy` | `same-origin` |
| `Cross-Origin-Opener-Policy`, `Cross-Origin-Resource-Policy` | `same-origin` |

The app loads nothing from another origin: its scripts, stylesheets and fonts, `data:` images (Vite inlines small images), and `fetch` and `EventSource` to `/api/`. Its one inline script, the theme script of `index.html` that runs before the first paint, is allowed by its SHA-256. The build stage hashes every inline script of the built `index.html` and writes the hashes in place of the placeholder of `script-src` in `web/nginx/default.conf`: a change of the script needs no change of the policy. There is no `upgrade-insecure-requests` and no HSTS: TLS, if any, ends at the ingress (M1-13).

JavaScript, CSS, HTML, JSON and SVG are compressed with gzip for the browsers that accept it, the JSON of the referee included; the live stream never is.

### How it is built

| Stage | Role | Rebuilt when |
| --- | --- | --- |
| `build` | `node:26…-trixie-slim`: `npm ci`, `npm run build` (`tsc -b && vite build`), then the hash of the inline script | `npm ci` when `package.json` or `package-lock.json` changes; the build when any file of `web/` or `design/tokens.css` changes |
| `runtime` | `nginxinc/nginx-unprivileged:1.31…-alpine-slim`, the configuration of `web/nginx/` and `dist/` | The build changes |

- **Node** is the major version of `web/.nvmrc`, which the CI uses; the CI fails if the two differ. Debian rather than Alpine for the build stage: the C library of the CI runners, for the native binaries of the build tools.
- **The unprivileged nginx image** listens on 8080 and runs as user 101, so nothing in the image runs as root. The `slim` variant is nginx without dynamic modules (no njs, no image filter) on a minimal Alpine.
- **Updates.** The two base images are pinned by tag and digest. Dependabot (`docker` ecosystem, folder `/web`) proposes the new tags and digests, except a new major version of Node, which comes with a change of `.nvmrc`.

### Checks in the CI

The `web-image` job of [`ci.yml`](../.github/workflows/ci.yml) runs when `web/Dockerfile`, its ignore file, `web/nginx/`, `web/package.json`, `web/package-lock.json`, `web/.nvmrc`, `web/index.html`, `web/vite.config.ts` or the workflow changes. A pull request that changes only the sources of the app does not run it: the `web` job builds the app on every pull request, and the release workflow is to build the image of every merge that changes `web/`, once it declares the image ([below](#what-the-release-workflow-needs)). The job pushes nothing, logs in to no registry and keeps no cache. It:

1. builds the image;
2. fails if the image is over 20 MB, lacks the build output or the configuration, holds a file of `design/`, runs as root or as a user that is not numeric, has the wrong title or revision label, or builds with another Node major version than `web/.nvmrc`;
3. checks that a `REFEREE_URL` with a path stops the container at start;
4. starts the image with a read-only file system, `/tmp` in memory and no capability, before the referee exists: `/healthz` and `/` answer 200, `/api/healthz` 502;
5. starts a stand-in referee (a few lines of Node, on the image of the build stage) under the name of `REFEREE_URL`, waits for nginx to find it without a restart, then expects: `/api/healthz?probe=1` to reach it as sent; its 404 body to come back untouched; `/` and two routes of the app to be `index.html`; a hashed script cached as immutable and a missing one a 404; `no-cache` on a page, `Server: nginx` without a version, and a CSP that allows the inline script of the page, hashed again by the job; on `/api/live`, the first event within 2 s while the stand-in holds the stream open for 3 s, uncompressed although the client accepts gzip, and no `Accept-Encoding` sent to the stand-in;
6. checks that nginx runs as user 101 and exits with code 0 on SIGQUIT.

### What the release workflow needs

The release workflow ([release.md](release.md)) does not build this image yet. One entry in `EXTRA_IMAGES` of [`plan.py`](../.github/scripts/release/plan.py) adds it:

```python
EXTRA_IMAGES = (
    ExtraImage(name="web", dockerfile="web/Dockerfile", context=".", paths=("web", "design/tokens.css")),
)
```

- **The context is the root of the repository**, not `web`: the Dockerfile copies `web/…` and `design/tokens.css`, and `web/Dockerfile.dockerignore` keeps everything else out. No build argument besides `REVISION` and `SOURCE`, which `build-image.sh` already passes.
- **Inputs**: any file of `web/` (the types generated from `crates/common` are committed under `web/src/types/generated/`) and `design/tokens.css`. The tables of release.md that list `web/` and `design/` as building nothing, and the cost of such a merge, change with it.
- **Push and deployment** need nothing more: the image becomes `ghcr.io/kowkowfr/chaos-arena-web:<sha>`, and the `deploy` script fills the entry `ghcr.io/kowkowfr/chaos-arena-web` (tag `unreleased` until then) of `arena-system/kustomization.yaml` in arena-deploy. The `web` Deployment waits in `ImagePullBackOff` until that first release.
- **Trivy**: the image holds Alpine packages (nginx, BusyBox, apk-tools, OpenSSL, PCRE2, zlib); the npm dependencies stay in the build stage. On the base image of today (Alpine 3.24.2), Trivy 0.76.2 finds no critical vulnerability, so the gate passes, and ten high ones with a fixed version (BusyBox, OpenSSL, musl, zlib) that the job summary lists. They go away with a newer digest of the base image, which Dependabot proposes every week.
