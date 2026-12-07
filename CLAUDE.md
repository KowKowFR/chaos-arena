# Chaos Arena — rules for coding agents

## Project
Red vs Blue on Kubernetes: Red injects faults, Blue (an on-call agent powered by Claude) detects and fixes them, a Rust referee scores every round and streams it to a React UI. `ROADMAP.md` lists every milestone and issue. Work on one issue at a time.

## GitHub
- Account: `kowkowfr`. Repositories: `kowkowfr/chaos-arena` (code, issues) and `kowkowfr/arena-deploy` (manifests). Project board: **Chaos Arena**.
- Use the `gh` CLI authenticated as `kowkowfr`; check with `gh auth status` before any GitHub action and stop if another account is active.
- Move the issue to "In progress" on the board when you start it.

## CI/CD
Keep workflows fast and cheap: path filters, `concurrency` with `cancel-in-progress` on PRs, `timeout-minutes` on every job, `Swatinem/rust-cache`, npm cache, prebuilt tools via `taiki-e/install-action`, Buildx with `type=gha` cache and `cargo-chef`, least-privilege `permissions`. Never add a step that talks to the cluster: deployment is GitOps only.

## Language
Everything is in English: code, identifiers, comments, commit messages, branch names, PR titles and descriptions, issue comments, docs.

## Attribution
Never mention Claude, Claude Code, Anthropic, AI or any assistant in commits, PR titles, PR descriptions, issue comments or code comments. No `Co-Authored-By` trailer, no "Generated with" footer, no session links. (Exception: the product itself talks to the Claude API; naming it in code and docs that describe that integration is fine.)

## Workflow for each issue
1. Start from an up-to-date `main` in a dedicated git worktree, on a branch named `<type>/<issue-number>-<short-slug>` (e.g. `feat/23-round-state-machine`).
2. Read the issue and its acceptance criteria. Implement only that scope.
3. Run the checks before pushing:
   - `cargo fmt --all --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo nextest run --workspace`
   - `cd web && npm run lint && npm test && npm run build` when `web/` changed
4. Commit with Conventional Commits (`feat:`, `fix:`, `chore:`, `test:`, `docs:`, `refactor:`, `ci:`), small and focused.
5. Open a PR to `main` using the PR template. The description ends with `Closes #<issue-number>`. Infra PRs in `arena-deploy` use `Refs kowkowfr/chaos-arena#<issue-number>`.
6. When the PR is open and CI is green, clean up the worktree:
   - `cd` back to the main checkout
   - `git worktree remove <worktree-path>` (use `--force` only if the branch is pushed)
   - `git worktree prune`
   - make sure no `.claude/worktrees/` or `.worktree*/` directory is left behind

## Code conventions
- Rust stable, edition 2021, workspace dependencies only (`[workspace.dependencies]`).
- Errors: `thiserror` in libraries, `anyhow` in binaries. No `unwrap()` or `expect()` outside tests.
- Async: `tokio`. HTTP: `axum` (servers), `reqwest` (clients). DB: `sqlx` with migrations in `migrations/`.
- Kubernetes access goes through the referee only. Agents never get Kubernetes credentials.
- External systems (Kubernetes, Prometheus, Claude API) sit behind traits so tests can use fakes.
- Every public function that holds logic has a unit test. Integration tests that need the real Claude API are `#[ignore]` by default.
- Web: TypeScript strict, function components, TanStack Query for REST, Zustand for live state, CSS variables from the design for light and dark themes.
- Web UI must match design/DESIGN.md and design/tokens.css; the files in design/reference/ are mockup sources to port, never to ship.

## Secrets
Never commit secrets. `.env`, API keys and kubeconfigs stay local. Use `.env.example` for documentation.
