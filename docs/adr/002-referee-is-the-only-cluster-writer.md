# ADR-002: The referee is the only cluster writer

- **Status:** Accepted
- **Roadmap:** M1-11, M1-12, M3-04 to M3-10, M3-12, M3-16, M4-07 to M4-09, M4-13

## Context

Red and Blue are driven by a language model, so their next action cannot be predicted. Blue also reads logs and events from the application Red has just broken; its prompt frames tool results as data, never instructions.

A round has to be fair, bounded and replayable: every action is validated, counted, scored and logged. None of that can be enforced if an agent holds a kubeconfig.

## Decision

Agents never get Kubernetes credentials. During a match, every read and every write on the cluster goes through the referee's HTTP API, and the referee is the only game component granted Kubernetes access. Four layers enforce it.

1. **Tools.** The referee exposes a fixed set of operations instead of the Kubernetes API.
   - Red has one write path: the attack endpoint. The attack is validated against the fault catalogue (8 fault kinds with bounds, mapped to Chaos Mesh objects or deployment patches), then applied by the referee. One attack per round, never the same kind twice in a row.
   - Blue has observation tools (`promql`, `pods`, `logs`, `events`, `describe`, `rollout_history`, results truncated to 2,000 characters) and action tools: `restart`, `scale` (1–5), `rollback`, `set_memory_limit` (≤ 1 GiB).
2. **Allow-lists and budgets.** Each side has its own API key and tool allow-list: Red cannot call Blue tools and vice versa. The budget is 30 calls per round; Blue gets at most 4 actions per round and 3 diagnosis attempts. Out-of-bounds requests are rejected and logged, and every verdict is stored in `tool_calls`.
3. **RBAC.** The `referee` ServiceAccount has write access only to deployments, pods and Chaos Mesh objects in `arena`, and read access to events and logs. The referee's Kubernetes client is scoped to the `arena` namespace.
4. **Network policies.** Agents can reach only the referee and `api.anthropic.com` over HTTPS. `arena` cannot reach `arena-system`, where the referee and the agents run.

"Only writer" is about the game. Argo CD remains the deployer (ADR-001), and the team keeps a kubeconfig for operations.

## Consequences

- The rules live in one place, and every call and verdict is recorded there. The live stream and the replay are built from that record.
- An agent that misbehaves or is misled by what it reads can do no more than its side's allow-listed tools, within bounds and budget.
- Both sides of the boundary are testable without a cluster: agents run against a fake referee, and the referee's Kubernetes client is a trait with a fake.
- Every new capability is a new referee tool. The V2 items follow that rule: a `traces` tool for Blue, a new fault kind and action for progressive delivery, and a human playing Blue with the same tools and budget.
- The referee is the most privileged game component and a single point of failure for a match. Its RBAC is deliberately narrow.
- The referee also undoes what it applied: it lifts the fault on a correct diagnosis and cleans up at the end of the round.

## Alternatives considered

- **One ServiceAccount per agent with narrow RBAC.** RBAC limits verbs and resources, but it cannot express game rules: parameter bounds, per-round budgets, one attack per round, a hidden answer sheet, a stored verdict per call. It also puts cluster credentials inside a process steered by model output.
- **A generic `kubectl` tool proxied by the referee.** No credentials in the agents, but the surface is the whole Kubernetes API again and bounds would have to be recovered by parsing commands.

## Open points

- Red "sees the catalogue, cluster state and its attack history" (M4-10), but the roadmap defines no Red observation tool. Whatever provides that state has to go through the referee.
- ~~Round cleanup triggers an Argo CD sync of `arena` (M3-12).~~ Settled in #53: the referee writes a sync operation on the `Application` `arena` through the Kubernetes API (`crates/referee/src/argocd`), with a Role in `argocd` limited to `get` and `patch` on that one object (arena-deploy, `docs/referee-rbac.md`). No Argo CD token, no network path to `argocd-server`.
