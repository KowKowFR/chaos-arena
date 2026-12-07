# ADR-001: GitOps with Argo CD

- **Status:** Accepted
- **Roadmap:** CI/CD principles, M0-02, M1-02 to M1-07, M2-08, M2-09, M3-12, M6-10

## Context

Chaos Arena runs on a single-node k3s cluster on a VPS. Its API server is reachable only through an SSH tunnel; port 6443 is not exposed publicly. Code and workflows live in `kowkowfr/chaos-arena`; Kustomize manifests and Argo CD applications live in `kowkowfr/arena-deploy`.

We need one deployment path where Git describes what runs, CI holds no cluster credentials, and the cluster can be rebuilt from scratch.

The game pulls the other way: Red's faults are live changes (Chaos Mesh objects or deployment patches) and must stay in place long enough for Blue to find them.

## Decision

1. **Argo CD is the only deployer.** It runs in the cluster and pulls from `arena-deploy`. A root `Application` in `apps/` owns one child application per area (platform, arena-system, arena), so adding a manifest to Git is enough to deploy it.
2. **CI never talks to the cluster.** The release workflow builds only the images whose code changed, tags them with the commit SHA and pushes them to `ghcr.io/kowkowfr/chaos-arena-<service>`. Its last step runs `kustomize edit set image` in `arena-deploy`, commits and pushes. Argo CD does the rest.
3. **Least privilege in CI.** The registry push uses `GITHUB_TOKEN`. Only the GitOps step uses `ARENA_DEPLOY_TOKEN`, a fine-grained token limited to `arena-deploy`.
4. **Default sync policy:** auto-sync with self-heal and prune.
5. **Deliberate exception: `arena` auto-syncs without self-heal.** Argo CD still deploys new commits there, but it does not revert live changes, so an injected fault stays visible during a round. The referee restores the namespace at round cleanup: it deletes the Chaos Mesh objects, triggers an Argo CD sync of `arena` and waits for 60 s of green SLOs before the next round.
6. **Bootstrap is the one manual step.** `up.sh`, run by a person, installs Argo CD, creates namespaces and secrets from a local `.env` and applies the root application. It is idempotent.

## Consequences

- No kubeconfig or cluster credential exists in GitHub. The only deployment secret in CI can write to one repository.
- A merge to `main` reaches the cluster without any manual step, and the cluster can be rebuilt with `up.sh` and Argo CD only.
- Outside `arena`, a manual change is reverted. Lasting changes go through `arena-deploy`.
- Inside `arena`, live state may differ from Git until the next sync: a manual `kubectl scale` is not reverted. This is what keeps faults in place, and it makes round cleanup part of the design. The tournament stops if green SLOs are not reached within 3 minutes.
- Secrets are not stored in Git. They come from the local `.env` used by `up.sh`; `.env.example` documents every variable.

## Alternatives considered

- **CI deploys directly** (`kubectl` or Helm from a workflow). Needs cluster credentials in GitHub and an API server reachable from the runners. Both contradict the tunnel-only API server and least-privilege CI.
- **Self-heal everywhere.** Uniform, but Argo CD would revert live changes to the target application in the middle of a round.
- **No auto-sync on `arena`.** Keeps faults visible too, but every release of the target application would need a manual sync.

## Open points

- The roadmap sets prune for "everything else" and does not say whether `arena` prunes.
- How the referee triggers the Argo CD sync at round cleanup, and which permission that needs, is not specified (see ADR-002).
- The V2 resilience gate (M7-03) runs a mini tournament from CI on a self-hosted runner. How that fits "CI never talks to the cluster" is not decided.
