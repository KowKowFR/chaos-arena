# ADR-003: Claude through the Messages API with plan API credits

- **Status:** Accepted
- **Roadmap:** M4-01 to M4-06, M4-13 to M4-15, M3-14, M3-15, M6-04

## Context

Red and Blue need a language model with tool use, streamed reasoning text for the Live screen and token counts for every call.

The budget is the monthly API credits that come with the Max plan. A full tournament runs for about 6 hours, so consumption has to be predicted before the run and tracked during it.

The codebase is a Rust workspace where HTTP clients use `reqwest` and external systems sit behind traits so tests can use fakes.

## Decision

1. **Messages API.** Agents call Claude with `POST /v1/messages`, authenticated by an API key (`x-api-key` and `anthropic-version` headers).
2. **Plan API credits.** A Console organization is linked to the Max plan to claim the monthly API credits, and one API key is created for the project.
3. **Own Rust client.** The `claude` crate is a `reqwest` client with typed requests and responses, retries with backoff on 429 and 5xx, tool use (`tool_use` and `tool_result` blocks, `stop_reason` handling) and SSE streaming.
4. **`Llm` trait.** Agent code depends on the trait, not on the client. It is implemented by the Claude client (`claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5`, `claude-fable-5-2`) and by an Ollama adapter. The model is chosen per side from the tournament config.
5. **Usage accounting.** Every call produces exactly one usage record: input, output and cache tokens read from `usage`, plus an estimated cost computed from a configurable price table. The record is reported to the referee (`POST /agents/usage`), which stores it with the model and duration, emits `llm.usage` and serves totals through `GET /api/usage?period=round|tournament|month`.
6. **API key handling.** The key is stored only in the cluster secret and in a local `.env`, and is never committed. The agents deployment reads it from the secret, and the network policy limits agent egress to the referee and `api.anthropic.com`.

## Consequences

- We own the protocol code: SSE parsing, accumulation of tool input JSON and retries are ours to write and to test, with recorded responses and captured streams. Tests that need the real API are `#[ignore]` by default.
- Agent loops can run against fakes, baselines or Ollama, and changing model is a configuration change.
- Cost figures are estimates from our own price table, not billing data. The table has to be kept current.
- Consumption is visible in the UI: estimated cost before launch, a credit bar on the Live screen and a monthly credit gauge on the Consumption page.
- The monthly credits bound what a tournament can spend. A cost dry run (3 rounds, extrapolated to the full tournament) gives a go/no-go before the full run, and prompt caching of the system prompt and tool definitions is planned to cut input cost.

## Alternatives considered

- **An SDK crate instead of our own client.** Less code to write. The roadmap plans a hand-written client and does not say why; what it gives is a client on the workspace HTTP stack that covers only what the agents use, with direct access to the streaming events and `usage` fields the accounting relies on.
- **Separately billed API usage.** Works the same technically. The project plans its consumption against the monthly plan credits instead.
- **Local models only (Ollama).** No credit limit. Kept as a second `Llm` implementation, not as the main path: the roadmap runs the agents on Claude.

## Open points

- Default models per side are chosen after the tool-calling reliability check (M4-14, `docs/model-check.md`).
- The amount of monthly credits and the price table values are not in the roadmap; the cost dry run (M6-04) measures real usage.
- What happens if the credits run out during a tournament is not specified.
- The role of the Ollama adapter (development, fallback or competitor) and the "connection mode" option of the new match screen (M5-06) are not defined.
