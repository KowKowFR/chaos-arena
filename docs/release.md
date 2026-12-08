# Release

The release workflow, [`release.yml`](../.github/workflows/release.yml), turns a commit of `main` into running services. It builds the images whose inputs changed, scans them, pushes them to `ghcr.io/kowkowfr/chaos-arena-<image>:<commit SHA>`, then writes their tags in `kowkowfr/arena-deploy`, where Argo CD picks them up. CI never talks to the cluster ([ADR-001](adr/001-gitops-with-argo-cd.md)).

```text
merge to main ─► CI (ci.yml) green ─► plan ─► build, scan, push (one job per image) ─► deploy: commit in arena-deploy ─► Argo CD syncs
```

## When a release runs

- **After every successful CI of a commit pushed to `main`** (`workflow_run` on the `CI` workflow). A commit whose checks failed is never released; the next green commit releases it with its own changes.
- **Superseded commits are skipped.** If `main` has moved on when the release of a commit starts, that release stops with a notice: the release of the newer commit includes it.
- **Releases never overlap.** They share one concurrency group and are never cancelled. GitHub keeps one waiting run per group, the newest; that is safe because each release works out by itself what is missing (below).
- **Manually**, from the Actions tab or with `gh workflow run release.yml` (see [Manual runs](#manual-runs)).

## What a release builds

The [planner](../.github/scripts/release/plan.py) gives each image its inputs, read from the commit being released:

| A change to | Rebuilds |
| --- | --- |
| `.github/scripts/release/build-image.sh` (the build command) | every image |
| `Dockerfile`, `.dockerignore` | every Rust image |
| `Cargo.lock`, `Cargo.toml`, the `Cargo.toml` of any crate, `.cargo/`, `migrations/`, a file of `crates/` outside any crate | every Rust image: `cargo build --workspace` unifies the features of the dependencies across crates |
| a file of a crate (sources, `build.rs`, `migrations/`, `prompts/`) | the images of the binaries built from that crate, directly or through its normal and build dependencies, from `cargo metadata` (today `observability` → `gateway`, `tasks`, `notifier`; `common` → `referee`, `agents`) |
| the `tests/`, `benches/` or `examples/` folder of a crate | nothing |
| a file of `web/` (the app, its dependencies, `web/Dockerfile`, `web/nginx/`), `design/tokens.css` | the web image |
| anything else: `docs/`, the rest of `design/`, `rust-toolchain.toml` (the builder image provides the compiler), the workflows | nothing |

A new crate, binary or context folder needs no change to the planner: the binaries come from `cargo metadata` and the build context from `.dockerignore`. Each binary gets an image. The web image is declared in `EXTRA_IMAGES` of `plan.py`, with its Dockerfile and its inputs; it is built from the root of the repository, because `web/Dockerfile` copies `design/tokens.css` as well as `web/` ([container-images.md](container-images.md#the-web-image)).

**What a change is compared with: the registry, not the previous commit.** All the commits of `main` since the inputs of an image last changed describe the same image. If GHCR has the image under one of them, the image is up to date and keeps that tag; otherwise it is built and tagged with the commit being released. As a result:

- the first release builds every image, since none exists;
- several commits merged before a release are all taken into account;
- after a failed or skipped release, the next one builds what is still missing;
- a re-run builds nothing, and an existing tag is never pushed again: tags never move.

## Jobs and permissions

The workflow defaults to `contents: read`; each job narrows or widens that:

| Job | Runs | Permissions and secrets |
| --- | --- | --- |
| `test` | on pull requests that change the release scripts: their unit tests | `contents: read` |
| `hold` | when releases are on hold: a warning, nothing else | none |
| `plan` | decides what to build; with two Rust images or more, compiles their shared dependency layer once | `contents: read`, `packages: read` |
| `build <image>` | one job per image: build, scan, push | `contents: read`, `packages: write` (the only job that can push, with the `GITHUB_TOKEN`) |
| `deploy` | writes the tags in arena-deploy | `contents: read`, `packages: read`, the secret `ARENA_DEPLOY_TOKEN` |

## Build, scan, push

1. **Build** into the Docker engine of the runner, nothing pushed: Buildx, the [`Dockerfile`](../Dockerfile) (`cargo-chef`), the GitHub Actions cache scope `image-deps` shared with the `images` job of `ci.yml`. The dependency layer is compiled once per `Cargo.lock` and reused by every image. The labels `org.opencontainers.image.title`, `.source` and `.revision` are stamped. Images are `linux/amd64`. The web image comes from [`web/Dockerfile`](../web/Dockerfile) instead (`npm ci` and the Vite build, then nginx), without the dependency layer or a layer cache: the `web-image` job of `ci.yml` builds it in about 25 seconds.
2. **Scan** with [Trivy](https://github.com/aquasecurity/trivy), downloaded at a pinned version and checked against its SHA-256. The high and critical vulnerabilities go to the job summary.
3. **Gate**: the job fails, and the image is not pushed, if it has a **critical vulnerability that a fixed version solves**. Critical vulnerabilities with no fix anywhere yet do not block releases, so that a flaw in the distroless base the team cannot fix does not stop every release; they show as a warning and in the summary.
4. **Push** with the `GITHUB_TOKEN`, only after the scan, and only if the tag does not exist yet. The packages are private (pulling them is M1-14).

### Vulnerability exceptions

When the gate blocks on a vulnerability that cannot be fixed right away (for example a fix that the distroless base image has not shipped yet), record an exception in [`trivyignore.yaml`](../.github/scripts/release/trivyignore.yaml) through a pull request: the identifier, a `statement` that says why and what will fix it, and an `expired_at` date at most 30 days away, after which the gate applies again. The usual fix for the base image is the weekly Dependabot pull request that bumps its digest in the `Dockerfile`; merging it rebuilds and redeploys every image.

## Deployment update

The tags live in the `images:` section of the kustomization that deploys each service (README of arena-deploy). The [`deploy` script](../.github/scripts/release/deploy.py) searches every kustomization for an entry named after the image and runs `kustomize edit set image` (pinned and checksum-verified, like Trivy):

- an **automatic release** writes the tags of the images published for its commit, and fills the entries still at the placeholder `unreleased`;
- a **manual run** writes the newest image of every service;
- a tag only **moves forward**: an entry that already names a later commit is left alone;
- a tag is written only if the image is in the registry;
- an image **without an entry is skipped with a notice**: `referee`, `agents` and `eval` today. The web image has its entry, `ghcr.io/kowkowfr/chaos-arena-web` in `arena-system/kustomization.yaml`, at `unreleased` until its first release fills it. The pull request that deploys a service in arena-deploy adds its entry with `newTag: unreleased`; the next release that publishes an image, or a manual run, fills it. Writing the entry from CI would decide where and how a service is deployed, which belongs in a reviewed pull request;
- everything goes into **one commit per release**, by `github-actions[bot]`, titled `chore(images): deploy chaos-arena <commit>`, with the old and new tags in its body. If `main` of arena-deploy moved meanwhile, the update is computed again on the new tip and pushed again, never forced. No change, no commit.

The first update of a kustomization (`arena/`, `arena-system/`) re-indents its `resources:` list once: that is how `kustomize edit` writes the file.

## The deployment token

Without the secret `ARENA_DEPLOY_TOKEN`, releases still build and push the images; the `deploy` job is skipped and the run shows the warning "Deployment not updated". Only the project owner can create the token:

1. GitHub → Settings → Developer settings → Personal access tokens → **Fine-grained tokens** → Generate new token.
2. Name `chaos-arena release`, resource owner `KowKowFR`, expiration **90 days** (set a reminder: an expired token makes the `deploy` job fail).
3. Repository access: **Only select repositories** → `KowKowFR/arena-deploy`.
4. Repository permissions: **Contents: Read and write**. Nothing else (Metadata: Read-only is added by GitHub).
5. In `KowKowFR/chaos-arena` → Settings → Secrets and variables → Actions → New repository secret, name `ARENA_DEPLOY_TOKEN`; or `gh secret set ARENA_DEPLOY_TOKEN --repo KowKowFR/chaos-arena`, which prompts for the value. Never paste the token in a command line, a file or an issue.
6. Run the workflow once, `gh workflow run release.yml --repo KowKowFR/chaos-arena`: it writes the tags of the images published so far.

To rotate it, create a new token, replace the secret, then delete the old token.

## Holding releases

A commit to `arena/` in arena-deploy re-syncs the `arena` namespace, which resets the faults and repairs of a round: **nothing may be released during a tournament**. CI cannot see the cluster, so the operator holds releases with a repository variable:

```sh
# Before the tournament, then check that no Release run is in progress.
gh variable set RELEASE_HOLD --body "tournament until 18:00" --repo KowKowFR/chaos-arena
# After it: resume, then release what was merged meanwhile.
gh variable delete RELEASE_HOLD --repo KowKowFR/chaos-arena
gh workflow run release.yml --repo KowKowFR/chaos-arena
```

While the variable is set, every release stops with the warning "Release on hold", builds nothing and writes nothing. Dry runs still work. A variable is preferred to disabling the workflow because each held release stays visible, and resuming is one explicit run.

## Rolling back

A rollback is a `git revert` of the `chore(images)` commit in arena-deploy (its README); Argo CD deploys the previous tag. An automatic release only rewrites the tag of an image it publishes, so the rollback stays until that service changes again on `main`, normally with the fix. A manual run brings every service to its newest image: do not start one while a rollback must stay, or limit it with `images`. Set `RELEASE_HOLD` as well to stop any release during the incident.

## Manual runs

```sh
gh workflow run release.yml --repo KowKowFR/chaos-arena                      # build what is missing, write every tag
gh workflow run release.yml --repo KowKowFR/chaos-arena -f images=gateway    # the same, for one image
gh workflow run release.yml --repo KowKowFR/chaos-arena -f force=true        # rebuild every image for this commit
gh workflow run release.yml --repo KowKowFR/chaos-arena -f publish=false -f images=notifier   # dry run
```

- `force` builds every image that has no tag for the current commit, even if an image with the same inputs exists, for example when an image is suspected to be wrong. Existing tags are never overwritten. The first release does not need it.
- A **dry run** (`publish=false`) builds and scans the images whose inputs changed in the last commit (all of them with `force`), without logging in to the registry, pushing or deploying. It can run on another branch with `--ref`, if that branch has the workflow.
- Publishing runs only on `main`.

## Cost

Each job is billed rounded up to the minute. Measured on the dry runs of the pull request that added the workflow: `plan` 7 to 19 seconds, the `build` of one image 70 to 77 seconds (mostly downloading the cached dependency layer, about 700 MB, then compiling the service's own crates in about 12 seconds and scanning in about 12 seconds), `test` 13 seconds. Expected billed minutes per merge, on top of `ci.yml`:

| The merge changes | Jobs | Billed minutes |
| --- | --- | --- |
| only `docs/` or `design/` other than `tokens.css`, or only tests | `plan` | 1 |
| one service, dependency layer cached | `plan`, one `build`, `deploy` | 4 (3 without the token) |
| `web/` or `design/tokens.css` (the web image) | `plan`, one `build`, `deploy` | 4 (3 without the token) |
| `observability` (three services) | `plan`, three `build`, `deploy` | 8 |
| `Cargo.lock`, a manifest or the `Dockerfile` (six images) | `plan` with the dependency layer (cached when `ci.yml` built it first, about 6 minutes otherwise), six `build`, `deploy` | 14, or about 20 when the dependencies are compiled |
| a pull request that changes the release scripts | `test` | 1 |
| any merge while releases are on hold | `hold` | 1 |

`deploy` is expected to take well under a minute: two checkouts, kustomize and one push.

## Updating the pinned tools

Actions are pinned by commit SHA and updated by Dependabot. Trivy and kustomize are pinned in the `env` of `release.yml`: to update one, change its version and its SHA-256 together, taken from the `checksums.txt` of the release and compared with the digest GitHub shows for the asset.
