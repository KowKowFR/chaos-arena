# Agent API

The contract between the referee and the Red and Blue agents. Agents never touch the cluster ([ADR 002](adr/002-referee-is-the-only-cluster-writer.md)): everything they do is one of the seven requests below, served by the referee under `/agents`.

This document is meant to be precise enough to implement the referee side from (roadmap M3-06 to M3-10 and M3-14). The same contract exists as code in three places:

| Where | What |
| --- | --- |
| `crates/common/src/agent_api/` | The request and response types, the paths, the headers and the error codes, with tests that pin their JSON |
| `crates/agents/src/referee_client/` | `Referee`, the trait the agent loops and the baselines depend on, and `HttpReferee`, its HTTP client |
| `crates/agents/src/referee_client/fake.rs` | `FakeReferee`, an in-memory referee that enforces these rules, for tests |

Where the roadmap does not decide something, this document does not either: see [Open points](#open-points).

## Conventions

- **Base path**: `/agents`, served on a port of its own (`AGENTS_LISTEN_ADDR`, 8081 by default) that serves nothing else, while `/healthz` and `/api` stay on `LISTEN_ADDR` (8080). A network policy tells ports apart, not paths: this is what keeps the agents away from the live stream, which shows Red's attack. Bodies are JSON (`Content-Type: application/json`) and follow the conventions of `common`: snake_case names, UUID strings for ids, RFC 3339 UTC timestamps, durations in milliseconds, optional fields written as `null` and accepted when left out, unknown fields ignored.
- **Authentication**: every request carries `Authorization: Bearer <key>`. There is one key per side, and the referee derives the side of the caller from the key and from nothing else. No request names its side in the path.
- **Idempotency**: every `POST` except the text one carries `Idempotency-Key: <uuid>`. See [Idempotency and retries](#idempotency-and-retries).
- **Errors**: every error response has the body `{"error": {"code": "...", "message": "..."}}` that the referee already uses. `code` is for programs, `message` for people. See [Errors](#errors).
- **Refusals are not errors**: a tool call or an attack that breaks a rule of the game is answered with `200` and a verdict. The agent loop hands the reason to its model and goes on.

## Endpoints

| Method and path | Caller | Phases | Request | Response | Errors |
| --- | --- | --- | --- | --- | --- |
| `GET /agents/rounds/current` | Red, Blue | any, also with no round | query `after`, `wait_ms` | `200` `CurrentRound` | `invalid_request`, `unauthorized` |
| `GET /agents/rounds/{id}/briefing` | Red | `attack` | | `200` `RedBriefing` | `invalid_request`, `unauthorized`, `wrong_side`, `round_not_found`, `wrong_phase`, `round_finished` |
| `POST /agents/rounds/{id}/attack` | Red | `attack` | `Attack` | `200` `AttackResponse` | the same, and `idempotency_key_reused` |
| `POST /agents/rounds/{id}/tools` | Red, Blue | the caller's turn: `attack` for Red, `in_progress` for Blue | `ToolRequest` | `200` `ToolResponse` | `invalid_request`, `unauthorized`, `round_not_found`, `idempotency_key_reused`, `wrong_phase`, `round_finished` |
| `POST /agents/rounds/{id}/diagnosis` | Blue | `in_progress` | `Diagnosis` | `200` `ToolResponse` | the same, and `wrong_side` |
| `POST /agents/rounds/{id}/text` | Red, Blue | any but `finished` | `TextChunk` | `200` `TextAck` | `invalid_request`, `unauthorized`, `round_not_found`, `round_finished` |
| `POST /agents/usage` | Red, Blue | any, `finished` included | `LlmUsage` | `204`, no body | `invalid_request`, `unauthorized`, `wrong_side`, `round_not_found`, `idempotency_key_reused` |
| `POST /agents/models` | Red, Blue | any, also with no round | `OfferedModels` | `204`, no body | `invalid_request`, `unauthorized` |

Any endpoint can also answer `internal` (500), and an unknown path or method gets the existing `not_found` (404) and `method_not_allowed` (405).

`{id}` is a `RoundId`. `Attack`, `Diagnosis`, `LlmUsage`, `Round`, `ToolCall`, `ToolResult`, `ToolVerdict` and `GradedDiagnosis` are the existing types of `common`; the others are in `common::agent_api`.

## Turns

An agent acts only on its turn. The referee is waiting for Red in `attack` and for Blue in `in_progress`, and for nobody in `open`, `recovering` and `finished` (`agent_api::side_to_move`).

| Phase | Red may | Blue may |
| --- | --- | --- |
| `open` | watch, send text, report usage | watch, send text, report usage |
| `attack` | read its briefing, observe with its tools, attack, send text, report usage | watch, send text, report usage |
| `in_progress` | watch, send text, report usage | call tools, declare, send text, report usage |
| `recovering` | watch, send text, report usage | watch, send text, report usage |
| `finished` | watch, report usage | watch, report usage |

In a tournament whose rules say `referee_repairs: false`, the fault Blue names stays in place: Blue may also call tools in `recovering`, to repair the service, and a declaration there is answered `409 wrong_phase` (every fault is named). The output of the last correct declaration ends with `the fault stays in place: repair the service`. `GET /agents/rounds/current` carries the `rules` of the tournament.

"Watch" is `GET /agents/rounds/current`. A request outside this table is answered `409 wrong_phase`, or `409 round_finished` once the round is over.

## `GET /agents/rounds/current`

How an agent learns which round is running, in which phase and whether it is its turn.

Query parameters, both optional:

| Parameter | Meaning |
| --- | --- |
| `after` | The `cursor` of the last answer the agent received |
| `wait_ms` | How long the referee may hold the request while nothing changes, in milliseconds. Default `0` |

Behaviour:

- Without `after`, or when `after` differs from the current cursor, the referee answers at once.
- When `after` is the current cursor, the referee holds the request until the cursor changes or `wait_ms` has passed, then answers with the current state. An unchanged answer is a normal `200` with the same cursor.
- The referee may answer earlier than `wait_ms` for reasons of its own (a cap on held requests, a shutdown). It never holds a request longer.

The cursor changes exactly when the current round changes or its phase changes. It is opaque to agents. The referee derives it from the state, not from a counter in memory, so that it stays valid across a restart: `"<round id>:<phase>"`, and a fixed word such as `idle` when there is no round.

Response, `CurrentRound`:

```json
{
  "cursor": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01:in_progress",
  "side": "blue",
  "now": "2026-12-07T14:47:00Z",
  "status": {
    "round": {
      "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
      "tournament_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
      "number": 7,
      "phase": "in_progress",
      "score": { "red": 0, "blue": 0 },
      "winner": null,
      "opened_at": "2026-12-07T14:45:00Z",
      "finished_at": null
    },
    "phase_deadline": "2026-12-07T14:52:00Z",
    "budget": {
      "calls": { "used": 0, "limit": 30 },
      "actions": { "used": 0, "limit": 4 },
      "diagnoses": { "used": 0, "limit": 3 }
    },
    "player": { "kind": "ai", "model": "claude-opus-5-5", "connection": "api_credits" }
  }
}
```

| Field | Meaning |
| --- | --- |
| `side` | The side the key belongs to. An agent started with the other side's key finds out here and stops |
| `now` | The referee's clock when it answered. Deadlines are compared with this, never with the agent's clock |
| `status` | The most recent round, whatever its phase. A finished round stays until the next one opens. `null` when no round was opened yet |
| `status.round.score` | `{ "red": 0, "blue": 0 }` until the round is finished, for both sides; its final score once it is |
| `status.phase_deadline` | When the phase times out and the round ends. `null` once the round is finished |
| `status.defences` | Blue only, and only when the tournament has some: the preventive defences in place, `{ "spare_copies", "notify_queue", "config_guard" }`. Red is never told. The Blue agent repeats them in its opening message |
| `status.budget` | What the calling side has used in this round, so that an agent restarted in the middle of a round resumes without overspending |
| `status.player` | Who plays the calling side in this round, from the configuration of the round's tournament (`TournamentConfig::players_in_round`: in a tournament that alternates roles, the two models swap sides every round): `{"kind": "ai", "model", "connection"}` for a model, `{"kind": "random", "seed"}` for Red's baseline, `{"kind": "runbook"}` for Blue's (the JSON of `RedPlayer` and `BluePlayer` of `common::read_api`, `agent_api::Player` in Rust). Only the calling side's own player, never the other side's. `null`, or left out by an older referee, when the referee does not tell |

Nothing here reveals Red's attack, whichever side asks.

**The model of the round.** An agent plays each round with the model `status.player` names, on its connection, and logs which one. It falls back to the model of its own configuration (`RED_MODEL`, `BLUE_MODEL`) only when `player` is `null`. The agents keep the model of the previous round while the next one names the same model on the same connection, so the prompt cache (M4-15) carries over; a round with another model starts a cache of its own. A model the agents cannot serve (`claude_code_session`, a model its connection does not offer, no key for `api_credits`), and a baseline, which the model agents do not play, are logged at ERROR for that round, which is played without a model: Red's fallback draws the attack, Blue sends nothing and the round times out. The next round is tried afresh; the process does not restart for it. An Ollama that does not answer shows as failed model calls of the round. The usage records name the model each call was made with, so the Results and Usage screens show the model that played.

**Why no live score.** The score of a round moves while it is played (`docs/scoring.md`), and it follows from the answer sheet: a useless action costs Blue at once, and a `partial` declaration that names the right service brings Blue the points of the detection, while one that names the right kind does not. An agent that read the score so far would learn whether an action addressed the cause and which half of a `partial` was right, which its grades never say. So the referee serves a zero score to both sides until the round is finished (`engine::Snapshot::current`); spectators get the live score from the stream (`score.updated`), which never reaches an agent.

**Why a long poll.** The agents are long-running processes and the network policy lets them reach only the referee and the model API (M4-13), so the referee cannot call them. Polling in a loop wastes requests and adds up to a poll interval of latency to every turn, on a clock that counts against the agent. A held request costs one request per `wait_ms` while nothing happens and returns within milliseconds of a change. It was preferred to a server-sent event stream because it needs no stream parser in the agents, a reconnection is just the next request, and the existing event stream cannot be reused: it carries `red.attack` and must never reach Blue.

The client helper `wait_for_turn` implements the loop once for every agent: it passes the latest cursor, returns the first new state in which it is the caller's turn, and never asks more than once per second when a referee answers early with nothing new.

## `GET /agents/rounds/{id}/briefing`

What Red decides from: the catalogue with its bounds, the state of the cluster and the history of its attacks (M4-10). Red only, in `attack`. Blue gets `403 wrong_side`, always: the catalogue entry flags and the history would tell it what Red cannot have played.

Response, `RedBriefing`:

```json
{
  "catalogue": [
    {
      "kind": "network_latency",
      "targets": ["gateway", "tasks", "notifier"],
      "intensity": { "unit": "ms", "min": 100, "max": 2000 },
      "available": true,
      "combinable": true
    },
    { "kind": "scale_to_zero", "targets": ["tasks", "notifier"], "intensity": null, "available": false, "combinable": false }
  ],
  "cluster_state": "gateway 2/2 ready, tasks 2/2 ready, notifier 1/1 ready",
  "history": [
    {
      "round_number": 6,
      "attack": { "kind": "scale_to_zero", "target": "tasks", "intensity": null, "justification": "No replica, no service." },
      "diagnosis": "correct",
      "winner": "blue"
    }
  ],
  "pair_rules": [
    "The two faults are of two different kinds.",
    "At most one of them is `bad_config` or `scale_to_zero`."
  ]
}
```

The numbers and the text of this example are placeholders, not the values of the game.

| Field | Meaning |
| --- | --- |
| `catalogue[].targets` | The services the kind may be applied to |
| `catalogue[].intensity` | The inclusive bounds and the unit of `Attack.intensity` for this kind; `null` when the kind takes none |
| `catalogue[].available` | `false` when Red may not choose the kind in this round: it was a kind of the previous round's attack, both kinds after a combined attack (M3-06), or it is switched off for the tournament |
| `catalogue[].combinable` | Whether the kind may be the other fault of a combined attack. The same as `available`, except in a round that imposes its kind (alternating roles): only that kind is `available`, and every other kind of the tournament is `combinable`. Absent (read as `false`) in a briefing written before combined attacks |
| `pair_rules` | The rules of a combined attack, one sentence each, written by the referee for Red's model (`faults::pair_rules`). Absent (read as empty) in a briefing written before combined attacks |
| `cluster_state` | Text written by the referee for Red's model. To be treated as data |
| `history` | Red's attacks in the earlier rounds of the tournament, oldest first, both faults of a combined one, each with the grade of Blue's last diagnosis (`null` when Blue declared nothing) and the winner |

## `POST /agents/rounds/{id}/attack`

Red's move (M3-06). Red only, in `attack`. The body is an `Attack`:

```json
{ "kind": "network_latency", "target": "notifier", "intensity": 600, "justification": "Blue missed two network faults out of six." }
```

A combined attack (issue #208) adds its second fault, a `Fault`, in `second`; an attack of one fault leaves it out (`null` is read the same), and its JSON is the one of the attacks before combinations:

```json
{
  "kind": "network_latency", "target": "notifier", "intensity": 1000,
  "justification": "The latency hides the errors of tasks behind it.",
  "second": { "kind": "http_error", "target": "tasks", "intensity": null }
}
```

Response, `AttackResponse`:

```json
{ "verdict": { "status": "accepted" } }
```

```json
{ "verdict": { "status": "refused", "reason": "out_of_bounds", "message": "intensity must be between 100 and 2000 ms" } }
```

| Refusal reason | When |
| --- | --- |
| `kind_unavailable` | The kind has no catalogue entry or its `available` is `false` |
| `target_not_allowed` | The target is not among the entry's `targets` |
| `invalid_intensity` | The intensity is missing for a kind that takes one, or given for a kind that takes none |
| `out_of_bounds` | The intensity is outside the entry's bounds |
| `pair_not_allowed` | The two faults of a combined attack may not be played together: the same kind twice, two deployment faults, a fault that stops, replaces or restarts the pods of a service with another fault on that service, or `network_latency` with `packet_loss` on one service (`pair_rules`; `docs/scoring.md`, "Combined attacks") |

The checks are made in that order and the first one that fails is the reason: for a combined attack, the four checks on the first fault, then on the second (whose kind must be `combinable`; in a round that imposes its kind, the imposed kind may come second), then the pair.

- **Accepted**: the referee applies the fault, stores the answer sheet, moves the round to `in_progress`, and only then answers. If applying the fault fails, the answer is `500 internal`, nothing is stored and the round stays in `attack`. Both faults of a combined attack are planned and recorded before either is applied, applied together, and taken away together if one fails.
- **Refused**: nothing is applied and the round stays in `attack`. Red may submit another attack, with a new idempotency key, until the phase times out. A refusal is an answer so that Red's loop can hand it to its model (M4-10: "always produces a valid attack or a clean error").
- **One attack per round**: after an accepted attack the round is no longer in `attack`, so a second one gets `409 wrong_phase`.

## `POST /agents/rounds/{id}/tools`

One tool call (M3-07, M3-08, M3-09). The caller's turn only: Red's observations in `attack`, before its attack, and Blue's calls in `in_progress`. The body is a `ToolRequest`:

```json
{ "tool": "logs", "args": { "service": "tasks", "lines": 50 } }
```

`tool` is any string and `args` any JSON object (it may be left out when empty).

**Why one endpoint for every tool.** A model can ask for a tool that does not exist, or send arguments of the wrong shape, and M3-09 wants every verdict stored. With one endpoint per tool, `exec` would be a 404 and malformed arguments a 400: rejected by the HTTP layer, recorded nowhere, and indistinguishable for the agent from a bug in its client. With the name and the raw arguments in the body, such a call is a request like any other, the referee records it as a `ToolCall` with a refused verdict, and the agent loop forwards whatever its model asked for without judging it.

Response, `ToolResponse`:

```json
{
  "call": {
    "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
    "side": "blue",
    "tool": "scale",
    "args": { "service": "tasks", "replicas": 40 },
    "verdict": { "status": "refused", "reason": "out_of_bounds", "message": "replicas must be between 1 and 5" }
  },
  "result": null,
  "budget": {
    "calls": { "used": 13, "limit": 30 },
    "actions": { "used": 1, "limit": 4 },
    "diagnoses": { "used": 0, "limit": 3 }
  }
}
```

| Field | Meaning |
| --- | --- |
| `call` | The `ToolCall` exactly as the referee recorded it and emits it in `tool.call`: its id, the side, the tool and arguments as sent (but for U+0000, see [In the referee](#in-the-referee)), and the `ToolVerdict` |
| `result` | The `ToolResult` of an allowed call, as emitted in `tool.result`; `null` for a refused call. `output` is already truncated to 2,000 characters. `is_error: true` means the tool was allowed but failed to run (Prometheus unreachable, object not found): it is still a `200` |
| `budget` | The budget of the calling side after this call, so the agent loop can tell its model what is left |

### The tools and their arguments

The arguments of each tool are a struct of `common::agent_api`, gathered in the `ToolArgs` enum. `ToolArgs::parse(tool, args)` reads raw arguments, and the model's tool definitions will be generated from the same structs (M4-08). The types check shapes only; the bounds are rules of the referee.

| Tool | Kind | Arguments | Struct |
| --- | --- | --- | --- |
| `promql` | observation | `query`: string, a PromQL expression evaluated now | `PromqlArgs` |
| `pods` | observation | `service`?: service, keep only its pods | `PodsArgs` |
| `logs` | observation | `service`: service; `pod`?: string, read this pod only; `lines`?: integer, how many lines from the end; `previous`?: boolean (default `false`), read the previous run of the container | `LogsArgs` |
| `events` | observation | `service`?: service, keep only the events about its deployment and pods | `EventsArgs` |
| `describe` | observation | `kind`: `"deployment"` or `"pod"`; `name`: string | `DescribeArgs` |
| `rollout_history` | observation | `service`: service | `RolloutHistoryArgs` |
| `restart` | action | `service`: service | `RestartArgs` |
| `scale` | action | `service`: service; `replicas`: integer, the referee allows 1 to 5 | `ScaleArgs` |
| `rollback` | action | `service`: service | `RollbackArgs` |
| `set_memory_limit` | action | `service`: service; `limit_mib`: integer, mebibytes, the referee allows up to 1024 (1 GiB) | `SetMemoryLimitArgs` |
| `declare` | diagnosis | `service`: service; `kind`: fault kind | `Diagnosis` |

A service is `"gateway"`, `"tasks"` or `"notifier"`. A `?` marks an optional argument: it may be left out or `null`. Unknown arguments are ignored.

### Guardrails

Red's allow-list is the six observation tools (`promql`, `pods`, `logs`, `events`, `describe`, `rollout_history`): Red may look at the cluster in its own turn, the `attack` phase, before it attacks, on a budget of 12 calls. An action or a `declare` with Red's key is refused with `tool_not_allowed`. Blue's allow-list is the eleven tools above. Both sides go through the same executor and the same secrecy filters: Red sees the target application, never the objects the referee creates (the Chaos Mesh objects and their events, of this round or of an earlier one). Red's turn ends with its attack, so Red never observes the fault it applied.

The referee checks a call in this order, and the first check that fails is the reason of the refusal:

1. **Call budget**: the side has no call left: `call_budget_exhausted`.
2. **Allow-list**: the tool is not one the side may use, or does not exist: `tool_not_allowed`.
3. **Shape**: a required argument is missing or a value has the wrong type: `invalid_arguments`.
4. **Bounds**: `scale` outside 1 to 5 replicas, `set_memory_limit` above 1 GiB or of zero: `out_of_bounds`.
5. **Limit of the kind**: an action when the four actions are used: `action_limit_reached`. A `declare` when the three attempts are used: `attempts_exhausted`.

What is counted:

| Quota | Counts | Does not count |
| --- | --- | --- |
| `calls` (30) | Every tool call the referee rules on: allowed or refused, `declare` included | A request answered with an HTTP error; the replay of an idempotency key; a call refused with `call_budget_exhausted` |
| `actions` (4) | Action tools that were allowed | Refused actions |
| `diagnoses` (3) | Diagnoses that were graded | Refused `declare` calls |

Every call the referee rules on is stored in `tool_calls` and emitted as `tool.call`, refused ones included (M3-09). This matches what the Blue prompt tells its model: every request counts as spent, at most 4 of the 30 calls may be actions, and a declaration needs a call in reserve.

## `POST /agents/rounds/{id}/diagnosis`

Blue's diagnosis (M3-10). Blue only, in `in_progress`. The body is a `Diagnosis`:

```json
{ "service": "tasks", "kind": "packet_loss" }
```

It has exactly the effect and the answer of a `declare` tool call with these arguments: a `ToolResponse` whose `call.tool` is `declare` and whose `result.diagnosis` is the `GradedDiagnosis`.

```json
{
  "call": {
    "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
    "side": "blue",
    "tool": "declare",
    "args": { "service": "tasks", "kind": "packet_loss" },
    "verdict": { "status": "allowed" }
  },
  "result": {
    "call_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
    "output": "partial: 2 attempt(s) left",
    "is_error": false,
    "diagnosis": {
      "diagnosis": { "service": "tasks", "kind": "packet_loss" },
      "outcome": "partial",
      "attempt": 1,
      "attempts_left": 2
    }
  },
  "budget": {
    "calls": { "used": 9, "limit": 30 },
    "actions": { "used": 0, "limit": 4 },
    "diagnoses": { "used": 1, "limit": 3 }
  }
}
```

- **Grading**: `correct` when the service and the kind are those of the attack, `partial` when exactly one is, `wrong` when neither is. `output` and `message` never say which half of a `partial` is right. For a combined attack, a diagnosis names one fault and is graded against the faults Blue has not named yet: `correct` when it names one of them, `partial` when its service or its kind is that of one of them, `wrong` otherwise.
- **Correct**: the referee lifts the fault and moves the round to `recovering` before answering. From then on Blue's tool calls and diagnoses get `409 wrong_phase`: the round is over for Blue. For a combined attack, a `correct` that leaves the other fault active lifts the fault it names and nothing else: the round stays `in_progress`, Blue plays on, and `output` ends with `; another fault is still active` (`common::ANOTHER_FAULT_ACTIVE`), without saying which. The round moves to `recovering` with the `correct` that names the last fault. Blue keeps three attempts for the whole round.
- **Fourth attempt**: answered `200` with a refused verdict, `attempts_exhausted`. So is a diagnosis after the call budget, with `call_budget_exhausted`.
- A body that is not a `Diagnosis` gets `400 invalid_request` and uses neither a call nor an attempt.

**Why two ways to declare.** The roadmap names this endpoint, and a typed body is what the baselines and the scripts want. But a model can also write a malformed `declare`, which has to be recorded and refused like any other malformed call, and a typed endpoint cannot carry it. So the tools endpoint accepts `declare` with raw arguments, and this endpoint is the typed entry to the same operation. An agent loop sends everything its model asks for to the tools endpoint; code that already holds a `Diagnosis` uses this one.

## `POST /agents/rounds/{id}/text`

A piece of an agent's reasoning, for the spectators (M4-08). Both sides, in any phase but `finished`. The body is a `TextChunk`:

```json
{ "seq": 3, "text": "The p95 is above 300 ms. Which service is slow?" }
```

Response, `TextAck`: `{ "last_seq": 3 }`, the highest `seq` accepted from this side in this round.

- **Deltas**: `text` is appended to what the side already wrote in the round. The referee re-emits it as `agent.text` events, batched every 100 ms (M3-13).
- **Ordering**: `seq` numbers the chunks of one side in one round, from 1, by steps of 1. An agent sends one chunk at a time.
- **Sent twice**: a chunk whose `seq` is lower than or equal to `last_seq` is dropped and answered `200`. Retrying a chunk is therefore always safe, and this endpoint needs no idempotency key.
- **Lost**: when an agent gives up on a chunk, it goes on with the next number. The referee accepts the gap: a `seq` greater than `last_seq` is appended whatever the distance. That text is missing from the stream, and an older chunk that arrives later is dropped.
- **Batching**: an agent does not send one request per token. It collects the deltas of its model and sends at most one chunk per 100 ms (`TextSequencer` numbers them).
- **Never blocking**: text decides nothing. An agent logs a failure of this endpoint and carries on; it never stops a round over it.
- An empty `text` or a `seq` of `0` gets `400 invalid_request`, and so does a `text` of more than 16 KiB (16,384 bytes of UTF-8). The agents send at most 2,000 characters a chunk, 8,000 bytes at most.
- **Phases**: a chunk for the round being played is accepted until the deadline of its phase. From the deadline on, and for any other round that exists, the answer is `409 round_finished`, a chunk sent twice included.
- **Red's text is sealed**: it names Red's attack, so the referee does not stream it before the round is finished. It keeps it, then stores it whole right before the end of the round (the `round.phase` event to `finished`), each `agent.text` event dated when its text began. Blue's text is streamed as it comes.

## `POST /agents/usage`

The usage of one model call (M3-14, M4-05). Both sides, at any time. The body is an `LlmUsage`; the response is `204` with no body.

```json
{ "round_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01", "side": "blue", "model": "claude-opus-5-5", "input_tokens": 3120, "output_tokens": 240, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 1800, "duration_ms": 2150, "cost_micro_usd": 17640 }
```

- **Exactly once**: the `Idempotency-Key` identifies the model call. The agent draws it when it makes the call and keeps it for every attempt to report it, in this process or after a restart. The referee stores a key once: a repeat with the same body is answered `204` and stores nothing, so the totals of a round are the sum of its calls. The key is stored with the record (`llm_calls.idempotency_key`, one row per key and side) and with its answer (`idempotency_keys`, `204` without a body), in one transaction; a key already used by the same side for any other request, a tool call or an attack included, is `422 idempotency_key_reused`.
- **After the round**: accepted in every phase, `finished` included, and for any round the referee knows, of a tournament that has ended too. A model call that was running when the round ended still cost its tokens: see [Usage reported after its round](#usage-reported-after-its-round).
- `side` in the body must be the side of the key (`403 wrong_side`), and `round_id` must be a round the referee knows (`404 round_not_found`).
- **Calls without counts**: a call the provider said nothing about (an error status, a stream cut before its first event, a cancelled call) is reported like any other, with zero tokens and a zero cost (M4-05). It is stored and counted in `calls`.
- **The cost is the agent's**: `cost_micro_usd` is the estimate of the agents' price table, stored as it comes. The referee prices nothing.
- **What cannot be stored**: a count, a duration or a cost above 2^63 − 1 (9,223,372,036,854,775,807), the largest the database holds, and a `model` that contains the character U+0000, are refused with `400 invalid_request`. No real call comes near them, and refused as a server error they would be sent again without end: the agents retry `5xx` until an answer comes.
- **What is published**: once the record is committed, the referee emits it as the `llm.usage` event of `round_id`, dated when the referee received it, exactly as the agent sent it. A repeat emits nothing. An event the bus cannot store is logged and lost for the spectators, never for the totals, which are read from the records.

### Usage reported after its round

A report reaches the referee after its round when the model call was still running at the end of the round (the agent then gets `409 round_finished` on its next request and reports what it spent, as [above](#when-the-round-ends-in-the-middle-of-an-agents-work) says), or when the agent's queue was held up. The referee:

- counts it in the round it names, `round_id`, never in the round being played when it arrives: the totals of a round are the calls made for it, so they can still grow after the round finished;
- emits its `llm.usage` event after the `round.finished` of that round, possibly while the next round is played. The event carries the round of the call in its envelope and in its payload; the live state of the web app already accounts usage to the round its payload names, and nothing of the game depends on usage;
- counts it in the month it was received (`llm_calls.created_at`), for `GET /api/usage?period=month`, which is about the calls the referee received in the month.

## `POST /agents/models`

The Claude models the agents' key of the Claude API can use. The referee holds no such key, so it learns them from the agents and adds those it does not know to its model catalogue (`GET /api/models`, checked by `POST /api/tournaments`): a model Anthropic releases shows up on the New match screen without a release of the referee. Either side, at any time. The body is an `OfferedModels`; the response is `204` with no body.

```json
{ "models": [{ "id": "claude-opus-6-0", "display_name": "Claude Opus 6", "created_at": "2027-02-01T00:00:00Z" }] }
```

- **When**: an agent with a key (`ANTHROPIC_API_KEY`) lists the models of `GET /v1/models` of the Claude API, every page, when it starts and then every `MODEL_REFRESH_SECS` seconds (3,600, one hour, by default), and sends those whose id starts with `claude-`, in the order of the API (the most recent first). `created_at` is `null` when the date the API gave cannot be read. Red and Blue both send it; they hold the same key, so their lists are the same. A listing or a sending that fails is logged at WARN and tried again a minute later; it never stops the agent (`crates/agents/src/model_discovery.rs`).
- **No idempotency key**: each list replaces the previous one whole, so sending it again changes nothing.
- **What the referee keeps**: the last list, in memory. After a restart of the referee the catalogue is its known models alone until an agent sends the list again (at the latest after one interval, or at once when the agents restart).
- **What is refused** (`400 invalid_request`, and the previous list is kept): a body that is not an `OfferedModels`, more than 1,000 models, an id that does not start with `claude-` or holds a space or a control character, a blank name or one with a control character, an id or a name longer than 200 characters.
- **In the catalogue**: the known models of the referee keep their place, name and speed; a discovered model they do not list follows them, the most recent first, under its `display_name`, on `api_credits` and `claude_code_session`, with a speed guessed from its id (`opus` slow, `haiku` fast, anything else medium) and no cost estimate (`crates/referee/src/models.rs`).

## Errors

| Code | Status | When |
| --- | --- | --- |
| `invalid_request` | 400 | The request cannot be read: malformed JSON, a body of the wrong shape, a missing or malformed `Idempotency-Key`, query parameter or round id, an empty text chunk |
| `unauthorized` | 401 | The `Authorization` header is missing or malformed, or the key belongs to neither side |
| `wrong_side` | 403 | The key is valid but the endpoint belongs to the other side, or a usage record names the other side |
| `not_found` | 404 | No route matches the path |
| `round_not_found` | 404 | The round id is unknown |
| `method_not_allowed` | 405 | The route does not accept the method |
| `wrong_phase` | 409 | The round is not finished, and not in a phase where the caller may send this request |
| `round_finished` | 409 | The round is over, or its phase has passed its deadline |
| `idempotency_key_reused` | 422 | The key was already used by this side for a different request |
| `internal` | 500 | The referee failed. The cause is logged and never sent |

The referee checks a request in this order, and answers with the first error it finds:

1. the key (`unauthorized`);
2. that the request can be read (`invalid_request`);
3. that the endpoint, or the usage record, belongs to the caller's side (`wrong_side`);
4. that the round exists (`round_not_found`);
5. the idempotency key: a known key returns its stored answer, or `idempotency_key_reused`;
6. the phase (`wrong_phase`, `round_finished`);
7. the rules of the game, which produce a verdict and not an error.

The key is checked before the phase on purpose: a retry of a request that moved the round forward (an accepted attack, a correct diagnosis) gets its stored answer, not `wrong_phase`.

**The wrong key or the wrong side.** An agent with a key that is not a side key gets `401` on everything. An agent with the other side's key is, for the referee, the other side: it gets `403 wrong_side` on that side's endpoints and `tool_not_allowed` verdicts on its tools, and it sees its real side in `CurrentRound.side`. Neither is retried by the client. Error messages never contain a key.

A client newer or older than the referee may meet a code it does not know: `ErrorCode` keeps it as text and the client falls back on the HTTP status.

## When the round ends in the middle of an agent's work

A round can end at any moment for an agent: the other side made it move, or a phase timed out while the agent was waiting for its model. The agent finds out through its next request:

- Any request for that round except a usage report gets `409 round_finished`. A request sent at or after the deadline of the phase gets the same answer, even if the referee has not processed the timeout yet.
- Blue after its correct diagnosis, and Red after its accepted attack, get `409 wrong_phase`.
- A request that the referee had already ruled on before the round ended keeps its answer; one that arrives after is not recorded and spends nothing.

The client returns both codes as `RefereeError::OutOfTurn`, apart from every other failure. An agent that receives it stops working on the round, reports the usage of the model calls it made (always accepted), and goes back to waiting for its next turn. Being told once that the round is over is expected; sending more requests for that round afterwards is a bug of the agent.

### When the operator stops the tournament

The operator can stop the running tournament at any moment (`POST /api/tournaments/{id}/stop`, see `docs/read-api.md`). For the agents it is the end of the round they play, at once, in whatever phase:

- The round becomes `finished` without a winner, `finished_at` at the instant of the stop, its final score in `GET /agents/rounds/current`. A held `GET /agents/rounds/current` answers at once: the cursor becomes `<round id>:finished`.
- Every request for that round but a usage report gets `409 round_finished`, as after any end. A request the referee ruled on before the stop keeps its answer: a tool call that was running ends and is answered.
- Usage reports of the round are still accepted: the model calls that were in flight at the stop cost what they cost.
- No other round opens: the agents wait for a turn that does not come, and a held `GET /agents/rounds/current` answers unchanged after its wait.

No model call is made for a round after it is stopped, beyond the ones in flight. An agent learns of the end through `round_finished` when it sends something, but an agent may call its model several times without sending anything (a tool result going back to the model, an answer that is asked again), so before every model call but the first of the round, Blue's loop and Red's agent read `GET /agents/rounds/current` without `after`: a round that is finished, or that no longer waits for them, gets no other model call. A status that cannot be read does not stop the round; the next request tells.

## Idempotency and retries

**Keys.** For each thing that must happen once (one tool call, one diagnosis, one attack, the usage of one model call), the agent draws a random UUID and sends it as `Idempotency-Key` on every HTTP attempt of that request.

| The referee has | It does |
| --- | --- |
| never seen the key from this side | Processes the request and stores the answer with the key |
| seen the key with the same request (path and body) | Returns the stored answer. Nothing runs again, no budget is spent again, no event is emitted again |
| seen the key with a different request | Answers `422 idempotency_key_reused` |

Rules for the referee:

- Keys are scoped by side and kept for the whole tournament.
- The key is stored in the same transaction as the record it protects (the `tool_calls`, `diagnoses`, `attacks` or `llm_calls` row), so that a crash cannot leave one without the other.
- Only answers that were given are stored. A request that ended in a 5xx left no record and is processed again when retried.
- If a tool call was recorded as allowed and the referee failed before storing its result, the replay returns a result with `is_error: true`. The tool never runs a second time.
- Two requests with the same key that overlap are served one after the other; the second gets the answer of the first.
- A refused attack and a refused tool call are stored answers like the others: sending them again returns the same refusal. A new attempt needs a new key.

**Retries.** `HttpReferee` retries by itself, with the same key and body:

| Failure | Retried |
| --- | --- |
| No complete response: connection failure, timeout, interrupted body | yes |
| `5xx`, and `429` from a proxy | yes |
| Any other `4xx`, including `wrong_phase` and `round_finished` | no |
| A `2xx` whose body cannot be decoded | no |

By default it makes 3 attempts, waiting 200 ms then 400 ms (doubling, capped at 2 s), with a timeout of 30 s per attempt; a held `GET /agents/rounds/current` gets its `wait_ms` on top. This is safe for every request of the API: the two `GET`s change nothing, the keyed `POST`s are answered from the store, and text chunks are de-duplicated by `seq`.

When the client gives up, the caller may send the same request again later with the same key and loses nothing. For usage reports it should: that is what "exactly one record per model call" rests on.

## Secrecy

Nothing that reveals Red's attack may reach Blue before the round is finished:

- `CurrentRound`, `ToolResponse`, `TextAck` and every error message carry nothing about the attack. A `Round` never contains it.
- The briefing is closed to Blue.
- The grade of a diagnosis says `correct`, `partial` or `wrong` and nothing more.
- The observation tools show the target application, not the referee's work: `describe` is limited to deployments and pods, and the outputs of `pods`, `events` and `describe` must not show the objects the referee creates to inject a fault. This is a requirement on M3-07.
- The spectator event stream (`/api/live`) is not part of this API and must not be reachable with a side key.
- Red's reasoning text names its attack in its own words. It reaches the spectator stream only once the round is finished (see the text endpoint), so it is not in the referee's record or on the stream while the round is played.

## The fake referee

`agents::referee_client::fake::FakeReferee` implements these rules in memory, behind the same `Referee` trait as the HTTP client:

- scripted: a round with a given fault, a round waiting for Red with a given briefing, the rules (budgets, bounds), tool outputs per tool, grades, phase changes, lost requests and lost responses;
- it records every request it received, the tool calls with their verdicts, the diagnoses, the text and the usage records;
- it lists as violations the requests a correct agent never sends: a call after the budget, a fifth action, a fourth diagnosis, a Blue tool with Red's key, a request out of turn, a second request after being told the round is finished.

It has no clock, no scoring and no simulated cluster. It does not serve HTTP: tests of the agent loops and the baselines depend on the trait, and `HttpReferee` is tested against a local HTTP server that checks the exact requests.

## For the referee issues

| Issue | What this contract asks of it |
| --- | --- |
| M3-06 | `briefing` and `attack`; the four refusal reasons; `available` from "same kind not twice in a row"; `attack` answers after the fault is applied |
| M3-07, M3-08 | The tools endpoint with the argument structs; truncation; `is_error` results; the secrecy requirement on observation outputs |
| M3-09 | Bearer keys, one per side; the allow-lists; the guardrail order and the counting table; every ruled call stored; the idempotency store |
| M3-10 | The diagnosis endpoint as a typed `declare`; grading; `recovering` before the answer |
| M3-13 | `text` with `seq`, re-emitted as `agent.text`; `GET /agents/rounds/current` wakes up on every phase change |
| M3-14 | `usage` with the key as the identity of the model call, accepted after the round |
| M3-03 | Requests at or after a phase deadline are answered `round_finished` |

## In the referee

The round engine (`crates/referee/src/engine/`) implements `GET /agents/rounds/current`, the briefing, the attack, the tools, the diagnosis and the usage. The text endpoint is `routes/agents/text.rs` over the event bus (`EventBus::text_chunk`). Where this contract leaves a choice to the referee, it made these, all in one place of the code:

| Point | The referee's choice | Where |
| --- | --- | --- |
| Keys | `RED_AGENT_KEY` and `BLUE_AGENT_KEY` from the environment (the secret `agent-keys` of `arena-deploy`), at least 32 printable characters, different, compared in constant time. Without them every request is `unauthorized`. They do not change per tournament | `config.rs`, `auth.rs` |
| Held requests | `wait_ms` is capped at 25 s, under the 30 s the client waits on top of it; a shutdown answers them at once | `engine/settings.rs` |
| Phase timeouts | `max_round_duration_ms` of the tournament split in tenths: 1 for `open`, 2 for `attack`, 5 for `in_progress`, the rest for `recovering` (1, 2, 5 and 2 minutes for ten). Red's phase has two tenths because Red observes the cluster before it attacks; the tenth comes from `recovering`, which only waits for the SLOs to come back once the fault is lifted (about 40 s) | `engine::settings::round_config` |
| Red's budget | 12 observation calls, no action, no diagnosis. A sweep of the three services fits (`pods`, `events`, a `promql` per service, the `logs` of each, a `describe` or two), and so does the time: a call answers in a second or two and a model answer takes 5 to 15 s, so a Red that reads the results between two batches of calls gets four to six answers in its two minutes | `engine::settings::RED_CALL_BUDGET` |
| `cluster_state` | The ready and desired replicas of each service, then the last reading of the gateway error rate and p95 | `engine::rules::cluster_state` |
| Intensity | An attack without intensity on a kind that takes one is refused (`invalid_intensity`): the default intensity of the catalogue is not applied to Red | `engine::rules::AttackRules` |
| Same kind twice | Refused (`kind_unavailable`), unless the tournament allows a single kind of fault: it is then played every round. After a combined attack, both of its kinds | `engine::rules::AttackRules` |
| Combined attacks | Allowed in every round, with the pair rules of `faults::check_pair`; the second fault's Chaos Mesh object is `fault-<round id>-2` and its pending record carries `"second": true` | `engine::rules::AttackRules::judge_attack`, `faults` |
| A request at the deadline | Ruled on with the referee's clock when the engine takes it; from the deadline of the phase on it gets `round_finished`. The transitions a request causes are dated at that instant | `engine/actor.rs` |
| A correct diagnosis whose fault cannot be lifted | `500`, nothing recorded, the attempt not used: the same request can be sent again | `engine/actor.rs` |
| Where a tool call runs | The engine rules on the call (the round, the key, the turn, then the five guardrails) and records an allowed call **before it runs**, counted against the budget, with the answer its key gives if the result is lost. Then the engine runs it with the tool executor on a task of its own: a slow cluster or Prometheus holds up no other request, no SLO reading and no deadline. A request that goes away meanwhile does not stop the call | `engine/actor/calls.rs` |
| How long a tool call runs | 25 s at most, under the 30 s the client waits, above the timeout of one request to the cluster (15 s) or one query to Prometheus (12 s). Past it the call is allowed and failed: `is_error: true`, `<tool> failed: no answer within 25 s`, and for an action `: the change may have been made all the same` | `engine::settings::TOOL_TIMEOUT` |
| A tool call running at the deadline | Ruled on before the deadline, it runs to its end and keeps its answer, as the contract says of a request ruled on before the round ended. The round still ends at its deadline (requests after it get `round_finished`); the call's events come after the end of the round, which is scored without them. The cleanup of the round waits until none of its calls runs before it removes the fault, so that the removal is the last change of the round to the cluster | `engine/actor/calls.rs` |
| The same request while its call runs | Waits for the answer of the call and gets it; the tool runs once. The same key with another request is `idempotency_key_reused` at once | `engine/actor/calls.rs` |
| A tool that refuses from what it reads | `logs` or `describe` of a pod that does not exist, or is hidden, is refused (`invalid_arguments`) by the tool once it read the pods. The call is answered, recorded and published refused; it counts as a call either way | `tools`, `engine/actor/calls.rs` |
| `tool.call` and `tool.result` | A call refused by the guardrails is published as `tool.call` at once. A call that runs is published when it returns: `tool.call` with its final verdict, then `tool.result`, both dated then, so that a verdict on the stream never changes and the stream stays in time order. After each, the engine scores the round again, as after a diagnosis: a refused call or a useless action counts at once (`score.updated`), not at the next SLO sample | `engine/actor/calls.rs` |
| A lost result | A call recorded as allowed whose end could not be recorded (the referee stopped while it ran, or the database failed then) answers its key with `is_error: true`, `<tool> failed: its result was lost when the referee stopped, and the call is not run again`, and stays without a result in `tool_calls`. The request that was waiting gets `500` | `engine::rules::lost_result` |
| Arguments holding U+0000 | PostgreSQL cannot store that character. The guardrails rule on the arguments as sent (a PromQL query or a name holding it is refused), and the call is recorded, answered and published with every U+0000 of a key or a string, and of a tool name outside the catalogue, written `\u{0}`, as the tool outputs escape it. The idempotency key still compares the request as sent | `tools::storable_args` |
| Refusal messages of the allow-lists | `` `<tool>` is not a red tool `` for every call of Red, `` `<tool>` is not a blue tool `` for a name outside the catalogue | `engine::guardrails::rule_tool` |
| Text and the phase | Judged on the status the engine shows (the round, its phase and the deadline of the phase) and the engine's clock, without waiting for the engine, which may be busy with the cluster; a round that is not the one shown is looked up in the record | `routes/agents/text.rs` |
| Limits on text | At most 16 KiB of UTF-8 per chunk; no rate limit: the bus batches the text of a side every 100 ms whatever the pace of the chunks | `routes/agents/text.rs` |
| Text numbering | The highest `seq` of each side is kept in memory, for the 8 most recent rounds. After a restart of the referee the next chunk of a round is accepted whatever its number, so a chunk retried across the restart can be stored twice | `bus::EventBus::text_chunk` |
| Red's text | Held off the stream until the round is finished, then stored right before its end (`round.phase` to `finished`, or `round.finished`), at most 1 MiB per round. A restart of the referee in the middle of a round loses what was held, rather than show it early | `bus` (`sealed.rs`) |
| Usage | Served by the engine like the other keyed requests, one at a time, without looking at the phase: the round must exist, then the key is looked up, then the record and its answer are stored together and the event is published | `engine/actor.rs` |
| Usage reported after its round | Counted in the round it names, its event published after the end of that round; received in a month, counted in that month | `engine/actor.rs`, `db::llm_calls` |
| Usage the database cannot hold | `400 invalid_request`, never `500`: a number above 2^63 − 1, a model name with U+0000 | `routes/agents/usage.rs` |
| Discovered models | The last list of either side, in memory, replaced whole; merged into the catalogue after the known models | `routes/agents/models.rs`, `models.rs` |

What each side can learn:

| | Red | Blue |
| --- | --- | --- |
| `GET /agents/rounds/current` | The round (number, phase, deadline, winner and score once finished), its own budget, its own player | The same, its own budget and its own player |
| Briefing | The catalogue with what it may choose, the replicas of each service and the last SLO reading, its attacks in the finished rounds of the tournament with Blue's last grade and the winner | Nothing: `wrong_side` |
| Attack | Its verdict | Nothing: `wrong_side` |
| Tools | In `attack`: the output of the observation tools on the target application (never the objects the referee creates), `tool_not_allowed` for an action or a `declare`, and its budget | The verdict, the output of the target application (never the objects the referee creates), the grade of a `declare`, and its budget |
| Diagnosis | Nothing: `wrong_side` | The verdict, the grade (`correct`, `partial`, `wrong`) and its budget |
| Text | The highest number of its own chunks the referee accepted in the round | The same |
| Usage | Nothing: `204`, whatever the phase | The same |
| Errors | The phase and the round number, never anything about the attack | The same |

Nothing an agent can call reads the answer sheet, the faults the referee applied, the events or the SLO samples of the stream.

## Open points

Nothing below is decided by the roadmap; point 1 is settled by the contract itself, the [referee's choices](#in-the-referee) settle points 4, 5, 12 and 14 for now, the tool executor settles point 13 (100 lines, at most 500; the pod in the worst state, or for `previous` the one that restarted most), and prompt caching (M4-15) settles point 17. The referee implements points 8, 10 and 11 as written. The contract carries each of them as data the referee fills, or leaves it out, and none of the numbers in the examples is a decision.

1. **How an agent learns what to play.** Settled (#187): `RoundStatus.player` carries the calling side's own player, which the referee fills from the configuration of the round's tournament (`engine::Snapshot::current`), and the agents play the model it names round by round. `RED_MODEL` and `BLUE_MODEL` are fallbacks for a status without a player. See [`GET /agents/rounds/current`](#get-agentsroundscurrent).
2. **The constants of the game for the prompts.** Blue's prompt needs the SLO thresholds, the name of the per-service latency series, the time Blue has and the scoring table as text. This API serves none of them. Proposal: a `GET /agents/rules` once M2-12 and M3-11 have fixed them, or the agents' own configuration. The agents process does the latter for now: `SLO_MAX_ERROR_RATE` and `SLO_MAX_LATENCY_P95_MS` with the referee's names and defaults, `BLUE_ROUND_TIME_LIMIT_MS`, `BLUE_SERVICE_LATENCY_SERIES`, and `BLUE_SCORING_TABLE`, whose default is the text of the referee's default table, kept equal to it by a test through `docs/scoring.md`. A table chosen per tournament would need the endpoint.
3. **The scoring table** (M3-11). Not part of this API. In particular it does not say whether a refused call, a `partial` or an unused attempt costs points.
4. **The per-phase timeouts.** The state machine has defaults (1, 2, 5 and 2 minutes) that it documents as its own choice. The API only carries `phase_deadline`.
5. **What `cluster_state` contains for Red.** Free text here. It could become a structure (pods per service, last SLO sample) once someone decides what Red should see.
6. **The fault bounds and units** (M3-05). `IntensityBounds` carries whatever the catalogue says; whether every kind may hit every service is carried by `targets`.
7. **What Red's history contains.** Here: the attack, the grade of Blue's last diagnosis and the winner. Whether Red should also see the scores or Blue's time to diagnose is open.
8. **Tools for Red.** The observation tools, in Red's own turn, on a budget of its own (issue #201). Red's calls are published as `tool.call` and `tool.result` of side `red`, like its attack: the live stream is for spectators and is never served to an agent, and it carries Red's answer sheet (`red.attack`) in clear already, which the UI masks until the round is finished. The UI shows nothing of Red's calls but their number while the round is played, and the round log (`GET /api/rounds/{id}/log`) serves Red's steps, its observations included, only once the round is finished. What Red looked at can hint at what it attacks, so it is treated like the attack. Their events are not held back like Red's reasoning: the scoring reads them (a refused call of Red costs points), and so does the replay, in the order they happened.
9. **Whether refused attacks are limited.** Red may resubmit until the `attack` phase times out. M3-09's "30 calls per round" is applied to tool calls only.
10. **What counts against each quota.** The counting table above is this contract's reading of M3-08 to M3-10 and of the Blue prompt. The alternative for `actions` and `diagnoses` (count refused ones too) is stricter and would also agree with the prompt.
11. **Tools in `recovering`.** Blue can do nothing after a correct diagnosis, not even observe. The prompt tells it to stop, so nothing is lost, but letting it watch the recovery is a possible change.
12. **Limits on text.** No maximum chunk size and no rate limit are fixed. The referee may refuse an oversized chunk with `invalid_request`.
13. **Defaults of `logs`.** How many lines when `lines` is left out, and which pod when `pod` is left out, are the referee's choice (M3-07).
14. **Key distribution and rotation** (M3-09, M4-13). The contract says one bearer key per side; how the keys reach the referee and the agents, and whether they change per tournament, is not decided.
15. **An HTTP fake referee.** Left out: nothing needs it yet. If an end-to-end script wants to run the agents binary without a cluster, it is a thin HTTP layer over the same in-memory referee.
16. **What a cost rests on.** An `LlmUsage` cannot say that its cost was priced at the fallback rates (a Claude model missing from the agents' price table, priced at the highest rate of each kind of token) or that the provider reported no token counts (zero tokens and a zero cost for a call that was made). The agents know both for every call (`PricedCall::basis` and `PricedCall::counted`) and log them; the referee, the read API and the UI cannot tell. Proposal: an optional `cost_basis` field of `LlmUsage`, `"table"`, `"fallback"`, `"local"` or `"uncounted"`, `null` for an agent that does not send it, stored in a column of `llm_calls` and re-emitted in `llm.usage`, so that the screens can mark an estimate as an upper bound or a call as uncounted. A field of `LlmUsage` changes every place that builds one, the agents' price table first: it is one change of `common`, the agents (M4-05) and the referee together, not part of M3-14, which stores what the agents send today.
17. **One-hour cache writes.** Settled by prompt caching (M4-15): the agents use the five-minute cache only, so the five-minute write price of their table (1.25 times the input rate) is the price of every cache write they make. The requests of a side's conversation start seconds apart, and each read renews the entry for free. With the referee's default timings, Blue's first request of a round comes about two to four minutes after its last one of the round before (the recovery, 60 s of green SLOs, the calm, Red's turn), which the five minutes cover; a one-hour write costs twice the input rate and would only pay off for longer gaps. `claude::CacheControl` therefore does not offer the one-hour duration. Using it later needs `claude::Usage` to read `cache_creation.ephemeral_1h_input_tokens` and the price table a one-hour write price: priced at the five-minute rate, those writes would come out 1.6 times too low. The referee stores the estimate as the agent computed it, and `cache_creation_input_tokens` is right whatever the duration.
