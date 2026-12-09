# Chaos Arena — Development Roadmap

Red vs Blue: an AI agent (Red) injects faults into a Kubernetes application, another AI agent (Blue) must detect, diagnose and fix them. A Rust referee enforces the rules, scores every round and streams the match live to a web UI. Agents run on Claude through the Messages API.

This file is the source of truth for GitHub milestones and issues. Every `### M<x>-<yy>` heading below becomes one issue in its milestone.

## GitHub setup

Everything lives under the GitHub account **`kowkowfr`**.

| Item | Name | Purpose |
| --- | --- | --- |
| GitHub Project (board) | **Chaos Arena** | One board for the whole project: every issue of both repositories, grouped by milestone |
| Repository | `kowkowfr/chaos-arena` | Rust workspace (target app, referee, agents, claude client, eval), web UI, CI/CD workflows. **Single issue tracker.** |
| Repository | `kowkowfr/arena-deploy` | Kubernetes manifests (Kustomize) and Argo CD applications. Read by Argo CD only. |
| Container registry | `ghcr.io/kowkowfr/chaos-arena-<service>` | One image per binary |

Infra issues are tracked in `chaos-arena` but their code lands in `arena-deploy`; the PR description links the issue (`Refs kowkowfr/chaos-arena#<n>`).

Project board fields: `Status` (Todo, In progress, In review, Done), `Milestone`, `Area` (from the `area:*` label), `Priority`. Views: board by status, table by milestone, roadmap by milestone due date.

## CI/CD principles

- **Fast feedback**: path filters so Rust, web and docs changes only run their own jobs; `concurrency` cancels outdated runs of the same PR; every job has a `timeout-minutes`.
- **Caching everywhere**: `Swatinem/rust-cache` for Cargo, `actions/setup-node` cache for npm, Docker Buildx with the GitHub Actions cache (`type=gha`) and `cargo-chef` layers so dependencies are rebuilt only when `Cargo.lock` changes.
- **Prebuilt tools**: `taiki-e/install-action` for `cargo-nextest`, `cargo-audit` and `just` instead of compiling them on every run.
- **Build once**: release builds only the images whose code changed, tags them with the commit SHA, and never rebuilds the same SHA.
- **Least privilege**: `permissions:` set per workflow (`contents: read` by default, `packages: write` only for the release job). GHCR uses `GITHUB_TOKEN`; only the GitOps step uses a fine-grained token `ARENA_DEPLOY_TOKEN` limited to `arena-deploy`.
- **GitOps**: CI never talks to the cluster. It pushes images and updates tags in `arena-deploy`; Argo CD pulls.
- **Maintenance**: Dependabot for GitHub Actions, Cargo and npm, weekly and grouped.

## Labels

| Label | Meaning |
| --- | --- |
| `area:infra` | VPS, k3s, Argo CD, platform charts |
| `area:ci` | GitHub Actions, images, release |
| `area:target-app` | gateway, tasks, notifier, k6 |
| `area:referee` | Referee service |
| `area:agents` | Red, Blue, baselines, Claude client |
| `area:web` | Web UI |
| `area:eval` | Tournament runner, results |
| `area:docs` | README, ADRs, demo material |
| `type:feature` / `type:chore` / `type:test` | Kind of work |
| `priority:p0` | Required for the Friday demo |
| `priority:p1` | Nice to have for V1 |

## Milestones

| Milestone | Goal | Due | Suggested owner |
| --- | --- | --- | --- |
| M0 — Bootstrap | Both repos exist, workspace compiles, CI is green | Mon | P1 + P2 |
| M1 — Cluster & GitOps | VPS runs k3s, Argo CD deploys everything from Git | Tue | P1 |
| M2 — Target application | 3 instrumented services under constant load, SLOs in Prometheus | Tue | P1 |
| M3 — Referee | Rounds, faults, tools, scoring, event stream, API | Wed | P2 |
| M4 — Agents & Claude | Claude client, Blue and Red loops, baselines, token usage | Wed | P3 |
| M5 — Web UI | The six screens, light and dark, live data | Thu | P2 |
| M6 — Tournament & demo | Full tournament, results, replay, consumption, demo | Fri | P3 + all |
| M7 — V2 | Learning agents, resilience gate, human mode | Later | all |
| M8 — On-call Blue | Blue answers the demo app's real alerts; two models compared on the same incidents | Later | all |

Wednesday evening checkpoint: one Red vs Blue round, driven by Claude, on the real cluster, visible on the Live screen.

---

## M0 — Bootstrap

### M0-01 · Create the `chaos-arena` repository
Labels: `area:ci` `type:chore` `priority:p0`
Create the repo with a README stub, MIT licence, `.gitignore` (Rust, Node, `.env`, `.claude/worktrees/`, `.worktree*/`), and this `ROADMAP.md`.
- [ ] Repo exists with `main` protected (PR required, CI required)
- [ ] `.gitignore` covers build outputs, secrets and agent worktrees

### M0-02 · Create the `arena-deploy` repository
Labels: `area:infra` `type:chore` `priority:p0`
Empty Kustomize layout: `apps/`, `base/`, `arena/`, `arena-system/`, `platform/`.
- [ ] Repo exists with the folder layout and a README explaining the GitOps flow

### M0-03 · Add `CLAUDE.md` and `.claude/settings.json` to both repositories
Labels: `area:docs` `type:chore` `priority:p0`
Project rules for coding agents: English only, conventional commits, no attribution, worktree cleanup.
- [ ] Both files committed in both repos

### M0-04 · Set up the Cargo workspace
Labels: `area:ci` `type:chore` `priority:p0`
Workspace with empty crates: `common`, `gateway`, `tasks`, `notifier`, `referee`, `agents`, `claude`, `eval`. Shared `[workspace.dependencies]`, `rust-toolchain.toml` (stable), `rustfmt.toml`, Clippy lints in `[workspace.lints]`.
- [ ] `cargo build --workspace` and `cargo test --workspace` pass

### M0-05 · Scaffold the web app
Labels: `area:web` `type:chore` `priority:p0`
`web/` with Vite, React, TypeScript (strict), ESLint, Prettier, Vitest.
- [ ] `npm run build`, `npm run lint`, `npm test` pass

### M0-06 · CI workflow for pull requests
Labels: `area:ci` `type:feature` `priority:p0`
`.github/workflows/ci.yml` following the CI/CD principles: a `changes` job (`dorny/paths-filter`) feeding parallel `rust` (fmt, clippy `-D warnings`, nextest, audit) and `web` (lint, test, build) jobs; `Swatinem/rust-cache`, npm cache, `taiki-e/install-action`; `concurrency` with `cancel-in-progress`; `timeout-minutes`; read-only permissions; a final `ci-ok` job used as the single required status check.
- [ ] Runs on every PR; `ci-ok` is the required check on `main`
- [ ] A docs-only PR finishes in under 1 minute
- [ ] A Rust PR finishes in under 6 minutes with a warm cache

### M0-07 · Issue and PR templates
Labels: `area:docs` `type:chore` `priority:p1`
Issue templates (feature, bug) and a PR template with "What / Why / How to test / Closes #".
- [ ] Templates present and used by new issues and PRs

### M0-08 · Labels and milestones
Labels: `area:docs` `type:chore` `priority:p0`
Create every label and milestone listed in this file.
- [ ] Labels and milestones exist with due dates

### M0-09 · `common` crate: core domain types
Labels: `area:referee` `type:feature` `priority:p0`
`Round`, `Phase`, `Side`, `FaultKind`, `Attack`, `ToolCall`, `ToolVerdict`, `Diagnosis`, `Score`, `LlmUsage`, `Event` with serde (de)serialization.
- [ ] Unit tests round-trip every type through JSON

### M0-10 · Export shared types to TypeScript
Labels: `area:web` `type:feature` `priority:p1`
Derive `ts-rs` on `common` types and generate `web/src/types/generated/`. CI fails if generated files are stale.
- [ ] `cargo test -p common` regenerates the bindings
- [ ] Web build imports them

### M0-11 · Local development stack
Labels: `area:ci` `type:chore` `priority:p1`
`docker-compose.dev.yml` with PostgreSQL; `justfile` with `dev`, `test`, `lint`, `fmt`, `db-reset`.
- [ ] A new contributor runs the referee locally against Postgres in under 5 minutes

### M0-13 · Dependabot and CI maintenance
Labels: `area:ci` `type:chore` `priority:p1`
`.github/dependabot.yml` for `github-actions`, `cargo` and `npm` (weekly, grouped). Reusable composite action `.github/actions/setup-rust` shared by CI and release.
- [ ] Dependabot opens grouped PRs
- [ ] CI and release use the composite action

### M0-14 · GitHub Project board
Labels: `area:docs` `type:chore` `priority:p0`
Project **Chaos Arena** under `kowkowfr`, linked to both repositories, with the fields and views from "GitHub setup", every issue added, and the built-in workflows "Item added → Todo", "PR opened → In review", "Item closed → Done".
- [ ] Every issue of the roadmap appears on the board

### M0-12 · Architecture decision records
Labels: `area:docs` `type:chore` `priority:p1`
`docs/adr/` with ADR-001 (GitOps with Argo CD), ADR-002 (referee is the only cluster writer), ADR-003 (Claude through the Messages API with plan API credits).
- [ ] Three ADRs merged

---

## M1 — Cluster & GitOps

### M1-01 · Harden the VPS
Labels: `area:infra` `type:chore` `priority:p0`
OS updates, non-root sudo user, SSH keys only, `ufw` allowing 22/80/443, unattended security upgrades.
- [ ] Password login disabled, firewall active
- [ ] Steps recorded in `arena-deploy/docs/vps.md`

### M1-02 · Install k3s
Labels: `area:infra` `type:chore` `priority:p0`
Single-node k3s with Traefik. Kubeconfig distributed to the team; API server reachable only through an SSH tunnel.
- [ ] `kubectl get nodes` works from each laptop through the tunnel
- [ ] Port 6443 not exposed publicly

### M1-03 · Bootstrap script `up.sh`
Labels: `area:infra` `type:feature` `priority:p0`
Idempotent script: installs Argo CD, creates namespaces and secrets from a local `.env`, applies the root application.
- [ ] Running it twice changes nothing
- [ ] `.env.example` documents every variable

### M1-04 · Install Argo CD
Labels: `area:infra` `type:chore` `priority:p0`
Argo CD in `argocd`, admin password rotated, UI reachable through port-forward only.
- [ ] Argo CD syncs from `arena-deploy`

### M1-05 · App of apps
Labels: `area:infra` `type:feature` `priority:p0`
Root `Application` in `apps/` that owns one child application per area (platform, arena-system, arena).
- [ ] Adding a manifest to Git is enough to deploy it

### M1-06 · Namespaces, quotas and limit ranges
Labels: `area:infra` `type:feature` `priority:p0`
`arena`, `arena-system`, `monitoring`, `chaos-mesh`. `ResourceQuota` and `LimitRange` on `arena`.
- [ ] Pods without limits get defaults in `arena`

### M1-07 · Sync policies
Labels: `area:infra` `type:feature` `priority:p0`
`arena`: auto-sync without self-heal (faults must stay visible during a round). Everything else: auto-sync with self-heal and prune.
- [ ] Manual `kubectl scale` in `arena` is not reverted by Argo CD
- [ ] Manual change in `arena-system` is reverted

### M1-08 · Deploy Chaos Mesh
Labels: `area:infra` `type:feature` `priority:p0`
Helm chart through Argo CD with `chaosDaemon.runtime=containerd` and `chaosDaemon.socketPath=/run/k3s/containerd/containerd.sock`.
- [ ] A test `PodChaos` and `NetworkChaos` work against a sample pod

### M1-09 · Deploy kube-prometheus-stack
Labels: `area:infra` `type:feature` `priority:p0`
Prometheus with 3 days retention, Grafana optional, unused components disabled to save memory.
- [ ] `ServiceMonitor` objects in `arena` are scraped

### M1-10 · Deploy PostgreSQL
Labels: `area:infra` `type:feature` `priority:p0`
Single PostgreSQL in `arena-system` with a persistent volume and a nightly `pg_dump` CronJob kept for 7 days.
- [ ] Data survives a pod restart

### M1-11 · Referee RBAC
Labels: `area:infra` `type:feature` `priority:p0`
ServiceAccount `referee` with write access only to deployments, pods and Chaos Mesh objects in `arena`, read access to events and logs.
- [ ] `kubectl auth can-i` checks documented and passing

### M1-12 · Network policies
Labels: `area:infra` `type:feature` `priority:p0`
`agents` can reach only the referee and `api.anthropic.com` (HTTPS). `arena` cannot reach `arena-system`.
- [ ] Policies verified with a debug pod

### M1-13 · Expose the web UI
Labels: `area:infra` `type:feature` `priority:p1`
Traefik `IngressRoute` with basic auth middleware; TLS with cert-manager if a domain is available.
- [ ] UI reachable only with credentials

### M1-14 · Pull images from GHCR
Labels: `area:infra` `type:chore` `priority:p0`
Image pull secret in `arena` and `arena-system`, or public packages.
- [ ] A pod pulls a `ghcr.io` image successfully

---

## M2 — Target application

### M2-01 · `tasks` service
Labels: `area:target-app` `type:feature` `priority:p0`
axum + sqlx: `GET/POST /api/tasks`, `GET/DELETE /api/tasks/{id}`, validation, migrations. Calls `notifier` on creation.
- [ ] Integration tests with a real Postgres (testcontainers or CI service)

### M2-02 · `notifier` service
Labels: `area:target-app` `type:feature` `priority:p0`
Receives `POST /events`, simulates a notification with a small delay, returns 202.
- [ ] Unit and HTTP tests

### M2-03 · `gateway` service
Labels: `area:target-app` `type:feature` `priority:p0`
Public entry point, proxies `/api/tasks` to `tasks` with `reqwest`, configurable timeout.
- [ ] Propagates request ids and upstream status codes

### M2-04 · Health and readiness probes
Labels: `area:target-app` `type:feature` `priority:p0`
`/healthz` (alive) and `/readyz` (dependencies reachable) on every service.
- [ ] Readiness fails when a dependency is down

### M2-05 · Prometheus metrics
Labels: `area:target-app` `type:feature` `priority:p0`
`/metrics` with request count by route and status, and a duration histogram (`metrics` + `metrics-exporter-prometheus`).
- [ ] Metrics visible in Prometheus through a `ServiceMonitor`

### M2-06 · Structured logs and request ids
Labels: `area:target-app` `type:feature` `priority:p0`
JSON logs with `tracing`, `x-request-id` generated by the gateway and forwarded downstream.
- [ ] One request can be followed across the three services' logs

### M2-07 · Container images
Labels: `area:ci` `type:feature` `priority:p0`
Multi-stage Dockerfiles with dependency caching, distroless runtime, non-root user, image under 50 MB.
- [ ] Images build locally and in CI

### M2-08 · Release workflow
Labels: `area:ci` `type:feature` `priority:p0`
`.github/workflows/release.yml` on `main`: detect which binaries changed, build only those images in a matrix with Buildx, `cargo-chef` and `cache-from/cache-to: type=gha`, Trivy scan (fail on critical), push to `ghcr.io/kowkowfr/chaos-arena-<service>:<sha>`. Least-privilege permissions, `concurrency` group without cancellation so releases never overlap.
- [ ] A merge to `main` publishes only the changed images
- [ ] A rebuild with no dependency change reuses the cached dependency layer

### M2-09 · GitOps image update
Labels: `area:ci` `type:feature` `priority:p0`
Last release step: `kustomize edit set image` in `arena-deploy`, commit and push with a scoped token.
- [ ] Argo CD deploys the new version without any manual step

### M2-10 · Kubernetes manifests for the target app
Labels: `area:infra` `type:feature` `priority:p0`
Deployments, services, `ServiceMonitor`, requests and limits so CPU and memory faults have a visible effect.
- [ ] All pods ready in `arena`

### M2-11 · Constant load with k6
Labels: `area:target-app` `type:feature` `priority:p0`
k6 Deployment running a mixed read/create scenario at about 20 requests per second.
- [ ] Traffic visible in Prometheus 24/7

### M2-12 · SLO recording rules
Labels: `area:target-app` `type:feature` `priority:p0`
`slo:gateway_error_rate:30s` and `slo:gateway_latency_p95:30s`, plus per-service p95.
- [ ] Both series stable and green without faults

### M2-13 · Fault smoke test
Labels: `area:target-app` `type:test` `priority:p1`
Script that applies each of the 8 fault kinds manually and records the SLO impact.
- [ ] Every fault turns at least one SLO red

---

## M3 — Referee

### M3-01 · Service skeleton
Labels: `area:referee` `type:feature` `priority:p0`
axum app, config from env, `tracing`, graceful shutdown, `/healthz`.
- [ ] Runs locally and in the cluster

### M3-02 · Database schema
Labels: `area:referee` `type:feature` `priority:p0`
sqlx migrations: `tournaments`, `rounds`, `attacks`, `tool_calls`, `diagnoses`, `llm_calls`, `events`.
- [ ] Migrations run on startup; schema documented

### M3-03 · Round state machine
Labels: `area:referee` `type:feature` `priority:p0`
`open → attack → in_progress → recovering → finished` with a timeout per state; invalid transitions are errors.
- [ ] Unit tests cover every transition and timeout

### M3-04 · Kubernetes client
Labels: `area:referee` `type:feature` `priority:p0`
`kube-rs` wrapper scoped to the `arena` namespace: list pods, read logs, list events, describe, scale, restart, rollback, patch memory limit.
- [ ] Trait-based so it can be faked in tests

### M3-05 · Fault catalogue
Labels: `area:referee` `type:feature` `priority:p0`
The 8 fault kinds with their bounds, mapped to Chaos Mesh objects or deployment patches.
- [ ] Out-of-bounds parameters are rejected
- [ ] Every fault can be created and removed

### M3-06 · Red attack endpoint
Labels: `area:referee` `type:feature` `priority:p0`
`POST /agents/rounds/{id}/attack`: validates the attack, applies it, stores the hidden answer sheet.
- [ ] One attack per round, same kind not twice in a row

### M3-07 · Blue observation tools
Labels: `area:referee` `type:feature` `priority:p0`
`promql`, `pods`, `logs`, `events`, `describe`, `rollout_history`. Results truncated to 2,000 characters.
- [ ] Each tool has a unit test with a fake cluster

### M3-08 · Blue action tools
Labels: `area:referee` `type:feature` `priority:p0`
`restart`, `scale` (1–5), `rollback`, `set_memory_limit` (≤ 1 GiB). Maximum 4 actions per round.
- [ ] Out-of-bounds actions rejected and logged

### M3-09 · Tool guardrails
Labels: `area:referee` `type:feature` `priority:p0`
Per-side API keys, tool allow-list, budget of 30 calls per round, every verdict stored in `tool_calls`.
- [ ] Red cannot call Blue tools and vice versa

### M3-10 · Diagnosis endpoint
Labels: `area:referee` `type:feature` `priority:p0`
`POST /agents/rounds/{id}/diagnosis`: compares with the answer sheet, 3 attempts max, lifts the fault when correct.
- [ ] Correct, partial and wrong cases tested

### M3-11 · Scoring engine
Labels: `area:referee` `type:feature` `priority:p0`
Polls the SLO series every 2 s and applies the scoring table (detection time, diagnosis, recovery, penalties).
- [ ] Scoring is a pure function with table-driven tests

### M3-12 · Round cleanup
Labels: `area:referee` `type:feature` `priority:p0`
Deletes Chaos Mesh objects, triggers an Argo CD sync of `arena`, waits for 60 s of green SLOs before the next round.
- [ ] Tournament stops if green is not reached within 3 minutes

### M3-13 · Event bus and live stream
Labels: `area:referee` `type:feature` `priority:p0`
`tokio::sync::broadcast` channel, every event persisted in `events`, `GET /api/live` as Server-Sent Events with text deltas batched every 100 ms.
- [ ] A browser receives events in order with reconnection support

### M3-14 · Token usage ingestion
Labels: `area:referee` `type:feature` `priority:p0`
`POST /agents/usage` stores model, input, output and cached tokens, duration and estimated cost, then emits `llm.usage`.
- [ ] Usage totals per round match the sum of calls

### M3-15 · Read API for the UI
Labels: `area:referee` `type:feature` `priority:p0`
`GET /api/models`, `POST /api/tournaments`, `GET /api/tournaments/{id}/results`, `GET /api/rounds/{id}/log`, `GET /api/usage?period=round|tournament|month`.
- [ ] OpenAPI description generated with `utoipa`

### M3-16 · Kubernetes manifests for the referee
Labels: `area:infra` `type:feature` `priority:p0`
Deployment using the `referee` ServiceAccount, secrets from env, service, readiness probe.
- [ ] Referee runs in `arena-system` and reaches Prometheus and Postgres

### M3-17 · End-to-end round with scripted agents
Labels: `area:referee` `type:test` `priority:p0`
Test binary playing one full round with scripted Red and Blue against the real cluster.
- [ ] Round finishes with a consistent score and log

---

## M4 — Agents & Claude

### M4-01 · Console organization and API key
Labels: `area:agents` `type:chore` `priority:p0`
Link a Console organization to the Max plan to claim the monthly API credits, create an API key for the project, store it only in the cluster secret and local `.env`.
- [ ] Key works with a test request; never committed

### M4-02 · `claude` crate: Messages API client
Labels: `area:agents` `type:feature` `priority:p0`
`reqwest` client for `POST /v1/messages` with `x-api-key` and `anthropic-version` headers, retries with backoff on 429 and 5xx, typed request and response.
- [ ] Unit tests with recorded responses

### M4-03 · Tool use support
Labels: `area:agents` `type:feature` `priority:p0`
Tool definitions with JSON schemas, `tool_use` and `tool_result` blocks, `stop_reason` handling.
- [ ] A two-step tool conversation works against the real API in an ignored integration test

### M4-04 · Streaming support
Labels: `area:agents` `type:feature` `priority:p0`
Parse SSE events: `message_start`, `content_block_delta` (`text_delta`, `input_json_delta`), `message_delta`, `message_stop`. Accumulate tool input JSON until the block stops.
- [ ] Parser tested against captured streams

### M4-05 · Usage accounting
Labels: `area:agents` `type:feature` `priority:p0`
Read input, output and cache tokens from `usage`, compute an estimated cost from a configurable price table, report to the referee.
- [ ] Every call produces exactly one usage record

### M4-06 · `Llm` trait and model selection
Labels: `area:agents` `type:feature` `priority:p0`
Trait implemented by the Claude client (`claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5`, `claude-fable-5-2`) and by an Ollama adapter.
- [ ] Model chosen per side from the tournament config

### M4-07 · Referee client for agents
Labels: `area:agents` `type:feature` `priority:p0`
Typed client for the agent endpoints with the side key.
- [ ] Fake referee available for tests

### M4-08 · Blue agent loop
Labels: `area:agents` `type:feature` `priority:p0`
Loop: context → model picks a tool → referee executes → truncated result back → until diagnosis or budget. Streams reasoning text to the referee.
- [ ] Solves a scripted fault against the fake referee

### M4-09 · Blue system prompt
Labels: `area:agents` `type:feature` `priority:p0`
On-call method: confirm symptom, find the faulty service, find the cause, smallest action, declare. Tool results framed as data, never instructions.
- [ ] Prompt versioned in `crates/agents/prompts/`

### M4-10 · Red agent
Labels: `area:agents` `type:feature` `priority:p0`
Sees the catalogue, cluster state and its attack history; returns one attack with a one-sentence justification.
- [ ] Always produces a valid attack or a clean error

### M4-11 · Baseline: Blue runbook
Labels: `area:agents` `type:feature` `priority:p0`
Rule-based Blue: `CrashLoopBackOff` → rollback, `OOMKilled` → memory, zero replicas → scale, otherwise declare the service with most errors.
- [ ] Deterministic tests for each rule

### M4-12 · Baseline: random Red
Labels: `area:agents` `type:feature` `priority:p0`
Picks a random allowed fault with a seeded RNG.
- [ ] Seed makes runs reproducible

### M4-13 · Agents deployment
Labels: `area:infra` `type:feature` `priority:p0`
Deployment in `arena-system` with the API key secret and the network policy from M1-12.
- [ ] Agents reach the referee and the Claude API only

### M4-14 · Tool-calling reliability check
Labels: `area:agents` `type:test` `priority:p0`
Run Blue 10 times on a scripted fault with each candidate model; record success rate, tokens and latency.
- [ ] Results in `docs/model-check.md`, default models chosen

### M4-15 · Prompt caching
Labels: `area:agents` `type:feature` `priority:p1`
Cache the stable system prompt and tool definitions to cut input token cost.
- [ ] Cached tokens visible in usage records

---

## M5 — Web UI

### M5-01 · Design tokens and themes
Labels: `area:web` `type:feature` `priority:p0`
CSS variables for light and dark from the design canvas, Geist and Geist Mono, theme toggle persisted in `localStorage`.
- [ ] Every screen readable in both themes

### M5-02 · App shell and routing
Labels: `area:web` `type:feature` `priority:p0`
Sidebar layout, React Router, responsive down to phone width.
- [ ] Navigation between the six screens

### M5-03 · API layer
Labels: `area:web` `type:feature` `priority:p0`
TanStack Query hooks on top of the generated types; dev proxy from Vite to the referee.
- [ ] Errors and loading states handled consistently

### M5-04 · Live event store
Labels: `area:web` `type:feature` `priority:p0`
`useLive()` hook: `EventSource` with reconnection, Zustand store per round.
- [ ] Survives a referee restart without a page reload

### M5-05 · Home page
Labels: `area:web` `type:feature` `priority:p1`
Hero with animated logo, live score banner, round steps, security block, stack marquee, scroll reveal.
- [ ] Matches the design, respects `prefers-reduced-motion`

### M5-06 · New match: sides and models
Labels: `area:web` `type:feature` `priority:p0`
AI or baseline per side, model picker, connection mode.
- [ ] Choices sent as the tournament config

### M5-07 · New match: rules and launch
Labels: `area:web` `type:feature` `priority:p0`
Rounds, fault toggles, estimated cost, launch button.
- [ ] Launch redirects to the Live screen

### M5-08 · Live: scoreboard and phase timeline
Labels: `area:web` `type:feature` `priority:p0`
Scores, clock, six-phase progress bar driven by events.
- [ ] Updates in real time

### M5-09 · Live: agent cards with streaming text
Labels: `area:web` `type:feature` `priority:p0`
Model, state, typed reasoning with caret, token counters; Red target masked until reveal.
- [ ] Text appears progressively from `agent.text` events

### M5-10 · Live: Blue's investigation terminal
Labels: `area:web` `type:feature` `priority:p0`
Each tool call with its kind, arguments and result, newest at the bottom.
- [ ] Matches `tool.call` and `tool.result` events

### M5-11 · Live: service traffic map
Labels: `area:web` `type:feature` `priority:p1`
gateway → tasks → notifier with flowing dots; degraded edge in red and slower.
- [ ] Reacts to `slo.sample` events

### M5-12 · Live: latency chart and consumption card
Labels: `area:web` `type:feature` `priority:p0`
p95 chart with attack and diagnosis markers, token split and credit bar.
- [ ] Chart extends smoothly every 2 s

### M5-13 · Results page
Labels: `area:web` `type:feature` `priority:p0`
Three tabs (matchups), KPI cards, animated bars per fault, per-fault table.
- [ ] Data from `/api/tournaments/{id}/results`

### M5-14 · Replay page
Labels: `area:web` `type:feature` `priority:p0`
Step list, play/pause, reasoning, call and result per step, score at each step.
- [ ] Data from `/api/rounds/{id}/log`

### M5-15 · Consumption page
Labels: `area:web` `type:feature` `priority:p0`
Period tabs, counters, stacked tokens chart, model donut, monthly credit gauge, efficiency bars, recent calls, per-round table.
- [ ] Data from `/api/usage` plus live `llm.usage` events

### M5-16 · Web container and manifests
Labels: `area:infra` `type:feature` `priority:p0`
nginx image serving the build, `/api` proxied to the referee, Kubernetes manifests.
- [ ] UI served from the cluster behind the ingress

---

## M6 — Tournament & demo

### M6-01 · `eval` crate: tournament runner
Labels: `area:eval` `type:feature` `priority:p0`
CLI that starts a tournament with a config file, waits for completion and exports results as JSON and CSV.
- [ ] Resumable after an interruption

### M6-02 · Tournament configurations
Labels: `area:eval` `type:chore` `priority:p0`
Three matchups: Red AI vs Blue AI, Red AI vs Blue runbook, random Red vs Blue AI.
- [ ] Config files committed in `eval/configs/`

### M6-03 · Results aggregation
Labels: `area:eval` `type:feature` `priority:p0`
Per fault kind: resolution rate, median detection time, correct diagnosis rate, MTTR, useless actions, tokens per resolved round.
- [ ] SQL views tested against fixture data

### M6-04 · Cost dry run
Labels: `area:eval` `type:test` `priority:p0`
Run 3 rounds, measure real token usage, extrapolate the cost of the full tournament against the monthly credits.
- [ ] Go/no-go recorded before the full run

### M6-05 · Full tournament run
Labels: `area:eval` `type:chore` `priority:p0`
Run all three matchups (about 6 hours), Thursday evening.
- [ ] Results stored and exported

### M6-06 · Results analysis
Labels: `area:eval` `type:feature` `priority:p0`
Where the AI beats the runbook and where it loses, with two replayed examples.
- [ ] `docs/results.md` written

### M6-07 · Demo video
Labels: `area:docs` `type:chore` `priority:p0`
Recorded fallback of the full demo.
- [ ] Video available offline

### M6-08 · README
Labels: `area:docs` `type:chore` `priority:p0`
Architecture, one-command setup, game rules, technical choices, known limits.
- [ ] A newcomer can follow it end to end

### M6-09 · Demo script
Labels: `area:docs` `type:chore` `priority:p0`
Minute-by-minute script: CI/CD, live round, reveal, results, one failure explained.
- [ ] Two full rehearsals done

### M6-10 · Clean rebuild test
Labels: `area:infra` `type:test` `priority:p1`
Rebuild the cluster from scratch on the VPS with `up.sh` and Argo CD only.
- [ ] Everything green in under 30 minutes

---

## M7 — V2

### M7-01 · Learning Blue: post-mortem memory
Labels: `area:agents` `type:feature` `priority:p1`
After each round Blue writes a short post-mortem; the 3 most similar ones are added to its context next round (embedding search in Postgres with pgvector).
- [ ] Score curve over 10 consecutive rounds

### M7-02 · Learning Red: attack memory
Labels: `area:agents` `type:feature` `priority:p1`
Red remembers which attacks beat Blue and adapts.
- [ ] Arms-race chart in the results page

### M7-03 · Resilience gate in CI
Labels: `area:ci` `type:feature` `priority:p1`
Before a release, a 5-round mini tournament against the new version; block if MTTR regresses beyond a threshold.
- [ ] Gate runs on a self-hosted runner

### M7-04 · Human vs AI mode
Labels: `area:web` `type:feature` `priority:p1`
A person plays Blue from the UI with the same tools and budget.
- [ ] Playable end to end

### M7-05 · Combined faults
Labels: `area:referee` `type:feature` `priority:p1`
Two faults at once, delayed attacks, decoys.
- [ ] Scoring handles multiple answer sheets

### M7-06 · Model leaderboard
Labels: `area:eval` `type:feature` `priority:p1`
Elo rating across models and prompts.
- [ ] Leaderboard page

### M7-07 · Distributed tracing
Labels: `area:target-app` `type:feature` `priority:p1`
OpenTelemetry and Jaeger, plus a `traces` tool for Blue.
- [ ] Blue can follow a failing request across services

### M7-08 · Progressive delivery
Labels: `area:infra` `type:feature` `priority:p1`
Argo Rollouts canary; Red may push a bad version, Blue may abort it.
- [ ] New fault kind and action wired end to end

### M7-09 · AI commentator
Labels: `area:agents` `type:feature` `priority:p1`
Third agent commenting the match live on the Live screen.
- [ ] Comments streamed as a separate event type

## M8 — On-call Blue

Goal: take Blue out of the arena and put it on call for the demo application, and compare two models (for example Opus and Haiku) on the same work, in both roles and on the same incidents. The referee stays the only writer to the cluster (ADR 002): an incident goes through the same tool executor, guardrails and budgets as a round. Autonomy grows in steps, each one gated by measured results: shadow, then assisted, then limited autonomy.

### M8-01 · Model comparison protocol
Labels: `area:eval` `type:feature` `priority:p1`
A written protocol to compare two models: a head-to-head tournament with alternating roles (each model attacks in half of the rounds and defends in the other half), plus a qualification tournament per model as Blue against the random Red with a fixed seed, so both defenders face the same faults. Same rules and series for all three.
- [ ] `docs/model-comparison.md` describes the three tournaments, the metrics (rounds won, time to the correct diagnosis, partial diagnoses, useless actions, cost per resolved round) and how to read them
- [ ] Config files under `crates/eval/configs/comparison/`, run with one `eval series` command
- [ ] A first report: Opus against Haiku

### M8-02 · `alternate_roles` in the tournament runner
Labels: `area:eval` `type:feature` `priority:p1`
The runner refuses unknown keys, so a head-to-head with alternating roles can only be created from the UI or the API today.
- [ ] The runner accepts `alternate_roles` and reports the results by model, not only by side
- [ ] `--dry-run` estimates the cost with each model in both roles

### M8-03 · Qualification gate for an on-call model
Labels: `area:eval` `type:feature` `priority:p1`
A model may go on call only after passing a qualification run: 20 rounds against the random Red, every fault kind.
- [ ] Thresholds written down and checked by the runner: resolved rounds, median time to the correct diagnosis, useless actions, cost per incident
- [ ] Exit code and a one-line verdict per model

### M8-04 · Alerts from the demo app SLOs
Labels: `area:infra` `type:feature` `priority:p1`
Alertmanager rules on the existing SLO recording rules (error rate and p95 of the gateway), sent to a webhook of the referee. Code lands in `arena-deploy`.
- [ ] An alert fires within 1 minute of an SLO breach and resolves when the SLOs are green again
- [ ] Alerts are silenced while a tournament round is played, so rounds and incidents never mix

### M8-05 · Incident mode in the referee
Labels: `area:referee` `type:feature` `priority:p1`
An incident is opened by an alert instead of a round: no Red, no answer sheet. Blue gets the same tools, allow-list and budgets through the same executor; the incident ends when the SLOs stay green, when Blue escalates, or on a timeout.
- [ ] `incidents` table and events, stored like rounds
- [ ] Agent API: `GET /agents/incidents/current` and the tools endpoint for an incident
- [ ] Read API: list of incidents and the log of one incident

### M8-06 · Blue in incident mode
Labels: `area:agents` `type:feature` `priority:p1`
The same Blue loop and method, with an on-call prompt: `declare` becomes an incident report (faulty service, fault kind, evidence, actions taken, confidence) and Blue can escalate to a person.
- [ ] Prompt `blue-oncall-v1.md`
- [ ] The report is stored with the incident and graded later by a person (correct, partial, wrong)

### M8-07 · Shadow mode
Labels: `area:agents` `type:feature` `priority:p1`
Blue investigates every real alert with observation tools only and posts its report; it changes nothing. A person keeps the real on-call.
- [ ] Read-only allow-list enforced by the referee, not by the prompt
- [ ] Report posted to a notification channel (webhook) and shown in the UI

### M8-08 · Two models on the same incident
Labels: `area:eval` `type:feature` `priority:p1`
In shadow mode, two Blue models investigate each alert in parallel, both read-only, so they can be compared on real incidents and not only on injected faults.
- [ ] Each incident holds one report per model with its time, tool calls and cost
- [ ] A comparison table across incidents: agreement, accuracy once graded, time, cost

### M8-09 · Assisted mode
Labels: `area:web` `type:feature` `priority:p1`
Blue proposes an action (restart, scale, rollback) and a person approves or refuses it from the UI before the referee runs it.
- [ ] Approval with a timeout; a refused or expired proposal is never run
- [ ] Every proposal, decision and result is in the incident log

### M8-10 · Limited autonomy
Labels: `area:referee` `type:feature` `priority:p1`
Blue may run safe actions on its own (restart, rollback to the previous revision) for the fault kinds it diagnosed correctly in shadow mode; anything else is escalated.
- [ ] Allow-list per fault kind, switched on from measured shadow accuracy
- [ ] A kill switch that puts Blue back in shadow mode at once

### M8-11 · Timeline of a round or incident
Labels: `area:web` `type:feature` `priority:p1`
A compact, step-by-step view for people: one row per batch of calls with the local clock time, who, what, how long, and one sentence of explanation, plus the SLO turning red and green, the phases and the removal of the fault.
- [ ] The log of a round and of an incident carries phase, SLO change and fault removal steps, and the model time of each step
- [ ] "Timeline" tab in Replay and on the incident page; rows of the Results table link to the replay

### M8-12 · Game days
Labels: `area:eval` `type:feature` `priority:p1`
The random Red injects a fault at a random time outside tournaments, to test the on-call chain end to end: alert, incident, Blue, report, recovery.
- [ ] Scheduled drills with a fixed seed, off by default
- [ ] Drill results reported like a qualification run
