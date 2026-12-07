# Architecture decision records

Short records of the decisions that shape Chaos Arena. Each one takes about two minutes to read.

| ADR | Decision | Status |
| --- | --- | --- |
| [001](001-gitops-with-argo-cd.md) | GitOps with Argo CD: CI never talks to the cluster, and `arena` auto-syncs without self-heal | Accepted |
| [002](002-referee-is-the-only-cluster-writer.md) | The referee is the only cluster writer: agents never get Kubernetes credentials | Accepted |
| [003](003-claude-through-the-messages-api.md) | Claude through the Messages API with plan API credits, behind an `Llm` trait | Accepted |

## Format

Every record has the same sections:

- **Status** and the roadmap items it is based on
- **Context**: the forces behind the decision
- **Decision**: what we do
- **Consequences**: what follows, good and bad
- **Alternatives considered**: what the decision rules out and why
- **Open points**: what the roadmap leaves undecided

The facts come from [`ROADMAP.md`](../../ROADMAP.md) and [`CLAUDE.md`](../../CLAUDE.md). Where they are silent, the record lists an open point instead of deciding. Both files state decisions, not the discussion behind them, so the alternatives are the options each decision rules out.

A new record takes the next number and the same sections.
