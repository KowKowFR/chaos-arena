# Read API contract

The read API is what the web UI and the tournament runner call on the referee, besides the live stream. This document is its contract: the endpoints, what they take and return, their errors, the exact meaning of every number, and the points that are not decided yet.

The types live in `crates/common/src/read_api/` (`common::read_api`). Their TypeScript bindings are generated into `web/src/types/generated/` and imported from `web/src/types/index.ts`, and their OpenAPI description into `docs/read-api.openapi.json` (see [OpenAPI](#openapi)).

What the referee serves, in `crates/referee/src/routes/api/`, with the logic in `crates/referee/src/read_api/`:

| Endpoint | Status |
| --- | --- |
| `GET /api/models` | served: the catalogue of `crates/referee/src/models.rs`, its known models and the Claude models the agents discovered |
| `POST /api/tournaments` | served by the round engine |
| `POST /api/tournaments/{id}/stop` | served by the round engine |
| `GET /api/tournaments/{id}/results` | served |
| `GET /api/rounds/{id}/log` | served |
| `GET /api/usage` | served |

## Endpoints

| Method and path | Parameters | Request body | Response | Status |
| --- | --- | --- | --- | --- |
| `GET /api/models` | none | none | `ModelCatalogue` | 200 |
| `POST /api/tournaments` | none | `TournamentConfig` | `Tournament` | 201 |
| `POST /api/tournaments/{id}/stop` | `id`: tournament id | none | `Tournament` | 200 |
| `GET /api/tournaments/{id}/results` | `id`: tournament id | none | `TournamentResults` | 200 |
| `GET /api/rounds/{id}/log` | `id`: round id | none | `RoundLog` | 200 |
| `GET /api/usage` | query `UsageQuery`: `period`, `round_id`, `tournament_id` | none | `UsageReport` | 200 |

Paths are available as constants and builders in `common::read_api::paths`.

## OpenAPI

The OpenAPI 3.1 description of these endpoints is generated with `utoipa`, from the code:

- each handler describes its method, path, parameters, body and error statuses with `#[utoipa::path]`, and `ReadApi` (`crates/referee/src/routes/api/openapi.rs`) lists the handlers;
- the schemas are derived from the types of `common::read_api` and the types they carry, next to their serde derives, behind the `openapi` feature of `common`: the referee turns it on, the other crates do not depend on `utoipa`. The doc comments of the types are the descriptions.

It is published twice, as the same text:

- served by the referee at `GET /api/openapi.json`;
- committed as `docs/read-api.openapi.json`. The tests of the referee rewrite the file (`cargo test -p referee`), and CI fails when the committed file differs, like the TypeScript bindings.

Choices of the description:

- `ErrorCode` is an open vocabulary: a string whose known codes are listed as examples, not an enum, so that a generated client accepts a code it does not know. `ToolName`, which the round log carries, is described the same way.
- `RedPlayer` and `BluePlayer` are `oneOf` objects tagged by `kind`. The `RoundStep` of the round log flattens its `StepDetail`, which becomes an `allOf`.
- A field that may be `null` is not `required`: on input it may be left out. The referee still writes every field.
- The rustdoc links of the doc comments are written as plain text.
- The live stream (`GET /api/live`, Server-Sent Events) is not described: its contract is `web/src/live/contract.ts`.

A test checks values the referee writes (the catalogue, tournaments, results, round logs of a finished and of a running round, usage reports, error bodies) against the schemas of the description, more strictly than JSON Schema: an object may only hold the properties its schema declares.

## Conventions

The JSON conventions of `common` apply: `snake_case` names, ids as UUID strings, timestamps as RFC 3339 strings in UTC, durations as integer milliseconds (`_ms`), money as integer millionths of a US dollar (`_micro_usd`), optional fields always written (`null` when empty), unknown fields ignored on input.

Three rules are specific to this API.

1. **Secrecy.** Red's attack is served only for finished rounds. See [Secrecy](#secrecy).
2. **Derived numbers come from the referee.** Medians, totals and per-round averages are computed once, by functions of `common::read_api`. A rate travels as its numerator and its denominator. See [Derived numbers](#derived-numbers).
3. **Every list is bounded and no response is paginated.** See [Sizes](#sizes).

## Errors

Every error is an `ErrorBody`:

```json
{ "error": { "code": "invalid_config", "message": "rounds must be between 1 and 20, got 40" } }
```

`code` is an `ErrorCode`: stable, meant for programs, and open (a client must accept a code it does not know and fall back on the HTTP status). `message` is meant for people and never says anything about the attack of a round that is not finished.

| Code | Status | Meaning | Endpoints |
| --- | --- | --- | --- |
| `invalid_request` | 400 | Malformed JSON, a body that is not a configuration (a missing player, an unknown fault kind, a baseline on the wrong side), a malformed id in the path, a missing, unknown or inconsistent query parameter | all |
| `not_found` | 404 | No route matches the path | all |
| `tournament_not_found` | 404 | Unknown tournament id | stop, results, usage |
| `round_not_found` | 404 | Unknown round id | log, usage |
| `method_not_allowed` | 405 | The route does not accept the method | all |
| `tournament_running` | 409 | A tournament cannot be created while another one is running, or while the last round of a stopped one is being cleaned up | create |
| `tournament_not_running` | 409 | The tournament to stop has played its last round: it is finished, or ends once that round is cleaned up | stop |
| `series_full` | 409 | The series already holds 8 tournaments | create |
| `invalid_config` | 422 | The body is a configuration but breaks a rule; the message names it | create |
| `internal` | 500 | The referee failed; the cause is logged, never sent | all |

## `GET /api/models`

Everything the New match screen needs to build a configuration.

```json
{
  "models": [
    {
      "id": "claude-opus-5-5",
      "name": "Claude Opus 5.5",
      "connections": ["api_credits", "claude_code_session"],
      "speed": "slow",
      "round_cost_as_red_micro_usd": 120000,
      "round_cost_as_blue_micro_usd": 430000
    }
  ],
  "connections": [
    { "connection": "api_credits", "available": true },
    { "connection": "claude_code_session", "available": true },
    { "connection": "local_ollama", "available": false }
  ],
  "default_config": { "red": { "kind": "ai", "model": "claude-sonnet-5-5", "connection": "api_credits" }, "...": "..." },
  "round_duration_estimate_ms": 1080000
}
```

- `models`: in display order, ids unique. `speed` is `slow`, `medium` or `fast` (the three-bar indicator). The badge and the description of a model row are copy of the UI, keyed by `id`.
- `connections`: the three connections with whether each is set up on the referee's side (the "account linked" badge).
- `default_config`: the configuration the screen starts from. The defaults of the design reach the UI from here and from nowhere else.
- The two estimates are `null` when the referee has nothing to estimate from.

The referee serves the catalogue `POST /api/tournaments` checks the players against (`crates/referee/src/models.rs`), so the screen never offers a model the referee refuses. It is provisional: the four Claude models of the New match screen and a local Llama 3.3, always listed first, then the Claude models the agents discovered with their key of the Claude API that the referee does not know (`POST /agents/models`, `docs/agent-api.md`), the most recent first, under the name the API gives them, with a speed guessed from their id; only the API credits are available (not the `claude -p` session, not Ollama); no estimate yet. A model Anthropic releases therefore shows up here within one refresh of the agents (one hour by default), without a release of the referee.

Errors: none of its own.

## `POST /api/tournaments`

Creates a tournament and starts it at once. The body is a `TournamentConfig`; the response is the `Tournament`, with every default filled in.

```json
{
  "name": "Red AI vs Blue runbook",
  "series": "december-eval",
  "red": { "kind": "ai", "model": "claude-sonnet-5-5", "connection": "api_credits" },
  "blue": { "kind": "runbook" },
  "rounds": 20,
  "max_round_duration_ms": 600000,
  "blue_budget": { "tool_calls": 30, "actions": 4 },
  "faults": ["pod_kill", "network_latency", "packet_loss", "http_error", "cpu_stress", "memory_stress", "bad_config", "scale_to_zero"],
  "alternate_roles": false,
  "rules": { "preset": "standard", "max_faults": 2, "intensity": "full", "referee_repairs": true, "relaxed_pairs": false }
}
```

`rules` are the rules of play, optional (the `standard` preset when absent):

| Field | Values | What it changes |
| --- | --- | --- |
| `preset` | `max`, `standard`, `restricted`, `custom` | The label shown to people; the other fields are what the referee applies |
| `max_faults` | `1` or `2` | Faults Red may apply at once |
| `intensity` | `gentle` or `full` | `gentle` caps every intensity at its default value; `full` allows up to the measured maximum |
| `referee_repairs` | `true` or `false` | `true`: the referee lifts a fault as soon as Blue names it right. `false`: the fault stays and Blue may act in `recovering` to repair it; the referee removes it only at the end of the round |
| `relaxed_pairs` | `true` or `false` | Lifts the balance rules on combined attacks (two deployment faults, the same kind twice in a row). The technical rules stay |

The presets: `max` is 2 faults, `full`, `referee_repairs: false`, `relaxed_pairs: true`; `standard` is 2 faults, `full`, the referee repairs; `restricted` is 1 fault, `gentle`, the referee repairs. Whatever the rules, faults stay in the `arena` namespace, every round has its time limit and every fault is removed at the end of the round.


| Field | Required | Default | Rule |
| --- | --- | --- | --- |
| `name` | no | `null` | not blank, at most 64 characters |
| `series` | no | `null` | not blank, at most 64 characters |
| `red` | yes | | `{"kind":"ai","model","connection"}` or `{"kind":"random","seed"}` |
| `blue` | yes | | `{"kind":"ai","model","connection"}` or `{"kind":"runbook"}` |
| `connection` of an AI player | no | `api_credits` | `api_credits`, `claude_code_session` or `local_ollama` |
| `seed` of a random Red | no | `null` | unsigned 32-bit integer; `null` asks the referee to draw one |
| `rounds` | no | 20 | 1 to 20 |
| `max_round_duration_ms` | no | 600000 | not zero |
| `blue_budget.tool_calls` | no | 30 | not zero |
| `blue_budget.actions` | no | 4 | may be zero |
| `faults` | no | all eight | a set, never empty |
| `alternate_roles` | no | `false` | with `true`, both players are AI and `rounds` is even |
| `defences` | no | none | `{ "spare_copies", "notify_queue", "config_guard" }`, each a boolean; left out when none is on |

**Preventive defences.** `defences` makes the demo app sturdier before each round, once the end-of-round sync has put it back to Git: `spare_copies` scales `gateway-spare` and `tasks-spare` to one replica (out of reach of the faults, which select the main copy) and lets the gateway try each copy of tasks with a circuit breaker; `notify_queue` makes tasks answer without waiting for notifier, which it calls later with retries; `config_guard` makes each service refuse an absurd timeout or delay. The referee waits for them to roll out before opening the round. When the SLOs then stay green 60 s into `in_progress`, the attack did no harm: the round ends `parried` and Blue wins it. Nothing parries `network_latency`, `packet_loss`, `http_error` or `cpu_stress` on gateway.

A side is either an AI player with a model and a connection, or a baseline, and a baseline only exists for its own side: `{"kind":"runbook"}` is not a Red player and `{"kind":"random"}` is not a Blue player.

**Alternating roles.** With `alternate_roles`, the two models swap sides every round to be compared head to head:
- **Who plays which side.** In the odd rounds the model of `red` attacks and the model of `blue` defends; in the even rounds it is the other way round (`TournamentConfig::players_in_round`). The referee gives each agent the model of its side in each round (`RoundStatus.player`, `docs/agent-api.md`) and records the two players of every round (`RoundSummary.players`).
- **The faults are drawn so that both orders are comparable.** The rounds go by pairs (1 and 2, 3 and 4, ...), and both rounds of a pair are played with one kind of fault, imposed on Red (`TournamentConfig::pair_fault`): the briefing marks the other kinds unavailable, and an attack of another kind is refused with `kind_unavailable`. Each model therefore attacks, and defends, against the same kinds. The pairs take the kinds of `faults` in turn, in the order of the catalogue, starting over after the last: with 20 rounds and the eight kinds, the first two kinds are played by two pairs and the others by one. Red still chooses the target and the intensity.
- **The repeat rule.** "Not the same kind twice in a row" does not apply inside a pair. Two pairs in a row never share a kind when `faults` holds two kinds or more.
- **The comparison.** It is `MatchupResults.head_to_head` (see the results below).

The same type is the content of the configuration files of the tournament runner (M6-02). The three matchups of the evaluation are three files with the same rules and the same `series`:

| Matchup | `red` | `blue` |
| --- | --- | --- |
| Red AI against Blue AI | `{"kind":"ai","model":"claude-sonnet-5-5"}` | `{"kind":"ai","model":"claude-opus-5-5"}` |
| Red AI against the runbook | `{"kind":"ai","model":"claude-sonnet-5-5"}` | `{"kind":"runbook"}` |
| Random Red against Blue AI | `{"kind":"random","seed":42}` | `{"kind":"ai","model":"claude-opus-5-5"}` |

Validation, in this order:

1. The body must deserialize: otherwise `invalid_request`.
2. `TournamentConfig::problems` (the rules of the table above): otherwise `invalid_config`.
3. `ModelCatalogue::problems` (the model of each AI player is in the catalogue, is offered on its connection, and the connection is available): otherwise `invalid_config`. The referee's catalogue is provisional (`crates/referee/src/models.rs`): the four Claude models of the New match screen and the Claude models the agents discovered, on the API credits; the `claude -p` session and local models are not available.
4. The referee's own state: `tournament_running`, `series_full`.

The message of an `invalid_config` lists every rule the step breaks, separated by `; `. The tournament starts at once: its first round opens as soon as the load generator of `arena` runs (within 3 minutes, or the tournament stops).

Response (201):

```json
{
  "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
  "config": { "...": "the configuration, every default and the seed filled in" },
  "status": "running",
  "created_at": "2026-12-07T14:40:00Z",
  "ended_at": null,
  "stop_reason": null
}
```

`status` is `running`, `finished` (every round was played) or `stopped` (the operator stopped it, or the referee gave up, before the last round; it does not resume, and `stop_reason` says why). It always agrees with `ended_at` and `stop_reason`, which are what the database stores: no end is `running`, an end with a reason is `stopped`, an end without one is `finished` (`Tournament::new`). The runner waits for a status that is not `running` by polling the results.

## `POST /api/tournaments/{id}/stop`

Stops the running tournament: the Stop button of the Live screen. No body; the response is the `Tournament`, `200`:

```json
{
  "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
  "config": { "...": "..." },
  "status": "stopped",
  "created_at": "2026-12-08T09:12:00Z",
  "ended_at": "2026-12-08T10:41:27.418Z",
  "stop_reason": "stopped by the operator"
}
```

The tournament is recorded `stopped`, with the reason `stopped by the operator` (`Tournament::OPERATOR_STOP_REASON`) and `ended_at` the instant of the stop, before the answer is sent, and no other round opens. What else happens depends on where it stands:

| The tournament | The stop |
| --- | --- |
| plays a round, in any phase | The round ends at once with the outcome `stopped`, no winner, `finished_at` the instant of the stop. Its end, its mark of a stopped round (`rounds.stopped`) and the end of the tournament are one transaction. The stream gets the events of any end, in the same order: `round.phase` to `finished`, `score.updated` with the final score, `round.finished`. The round is then cleaned up like any other: its running tool calls end, its fault is removed (retried for 3 minutes, then left to the sweep), and that is the last thing the tournament does |
| waits for green before its next round | The wait ends; nothing is published |
| removes the fault of a round that ended | The cleanup goes on to its end; no other round follows |
| played its last round (it is cleaned up, or the end is being recorded) | Nothing: `409 tournament_not_running` |

- **Repeated calls are harmless.** A tournament that is already `stopped`, by the operator or by the referee, is answered as it is, `200`, and nothing changes: a stop sent again after a lost answer gets the same body. A `finished` tournament is `409 tournament_not_running`.
- **A restart of the referee** never resumes a stopped tournament: the end is recorded first. A fault whose cleanup did not finish is removed by the sweep at startup.
- **The scoring** of a stopped round keeps the points earned until the stop and adds none for its end (`docs/scoring.md`). The round counts in no statistic, and in `rounds_won.none`.
- **The agents** get `round_finished` from the stop on and make no other model call for the round (`docs/agent-api.md`, "When the operator stops the tournament").
- While the last round of a stopped tournament is cleaned up, which takes a moment, a creation gets `409 tournament_running`.

Errors: `invalid_request` (malformed id), `tournament_not_found`, `tournament_not_running`, `internal` (nothing changed: the stop can be sent again).

## `GET /api/tournaments/{id}/results`

The tabs of the Results screen, the rounds strip of the Live screen and the export of the runner. Served for a running tournament too.

```json
{
  "tournament_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
  "matchups": [
    {
      "tournament": { "id": "...", "config": { "...": "..." }, "status": "running", "created_at": "...", "ended_at": null, "stop_reason": null },
      "rounds_finished": 2,
      "rounds_won": { "red": 1, "blue": 1, "none": 0 },
      "score": { "red": 160, "blue": 170 },
      "overall": {
        "rounds": 2, "resolved": 1, "detected": 2, "detection_median_ms": 27500,
        "diagnosed": 1, "recovery_median_ms": 48000, "useless_actions": 1,
        "blue_tokens": 37710, "blue_tokens_per_resolved_round": 37710
      },
      "by_fault": [{ "kind": "pod_kill", "stats": { "rounds": 1, "resolved": 1, "...": "..." } }],
      "red": { "attacks_by_target": { "tasks": 1, "notifier": 1 }, "favourite_target": "tasks", "ineffective_attacks": 0, "combined_attacks": 0 },
      "usage": { "red": { "...": "..." }, "blue": { "...": "..." }, "total": { "...": "..." } },
      "rounds": [{ "round": { "...": "..." }, "outcome": "recovered", "attack": { "...": "..." }, "...": "..." }],
      "head_to_head": null
    }
  ]
}
```

- `matchups` holds the tournament of the URL and the other tournaments of its `series`, oldest first. A tournament without a series is alone. One request therefore feeds every tab.
- `by_fault` has one row per kind of fault the configuration allows, in the order of the catalogue, rows of zeros included. A combined attack (two faults, `Attack.second`) counts in the row of each of its two kinds, and once for each service it hits in `red.attacks_by_target`; `red.combined_attacks` counts them.
- `rounds` lists every round opened so far, in the order they were played, as `RoundSummary`.
- Everything but `tournament` follows from `rounds` (`MatchupResults::new`).
- `head_to_head` compares the two models of a tournament that alternates roles, `null` for any other tournament (`HeadToHead::new`):

```json
{
  "a": {
    "player": { "model": "claude-sonnet-5-5", "connection": "api_credits" },
    "points": 65,
    "rounds_attacking": 1, "won_attacking": 0, "combined_attacks": 0,
    "rounds_defending": 1, "won_defending": 0,
    "defence": { "rounds": 1, "resolved": 0, "detection_median_ms": 37000, "recovery_median_ms": null, "...": "..." },
    "usage": { "calls": 3, "cost_micro_usd": 149500, "...": "..." }
  },
  "b": { "player": { "model": "claude-opus-5-5", "...": "..." }, "points": 265, "...": "..." },
  "winner": "b"
}
```

  `a` is the model of `red` (Red in the odd rounds), `b` the model of `blue`. For each model:
  - `points` is its score in every round it played, on whichever side, the running round included;
  - `rounds_attacking` and `won_attacking` count the finished rounds it attacked and won, `combined_attacks` those in which it combined two faults, `rounds_defending` and `won_defending` the ones it defended;
  - `defence` is `DefenceStats` over the rounds it defended, with the detection and recovery medians;
  - `usage` adds up the calls it made on both sides; its `cost_micro_usd` is the cost of the model.

  The side a model played in a round is the one the referee recorded (`RoundSummary.players`), or the one the configuration gives for a round recorded without it. `winner` is `a` or `b`: the model with more points, then, with as many points, the one that won more rounds. It is `null` for a draw.

`RoundSummary`:

```json
{
  "round": { "id": "...", "tournament_id": "...", "number": 2, "phase": "finished", "score": { "red": 135, "blue": 40 }, "winner": "red", "opened_at": "...", "finished_at": "..." },
  "outcome": "in_progress_timed_out",
  "attack": { "kind": "packet_loss", "target": "notifier", "intensity": 30, "justification": "..." },
  "attack_effective": true,
  "detection_ms": 37000,
  "recovery_ms": null,
  "diagnoses": [{ "diagnosis": { "service": "tasks", "kind": "packet_loss" }, "outcome": "partial", "attempt": 1, "attempts_left": 2 }],
  "useless_actions": 1,
  "usage": { "red": { "...": "..." }, "blue": { "...": "..." }, "total": { "...": "..." } },
  "players": {
    "red": { "kind": "ai", "model": "claude-sonnet-5-5", "connection": "api_credits" },
    "blue": { "kind": "ai", "model": "claude-opus-5-5", "connection": "api_credits" }
  },
  "attack_ms": 64000,
  "defence_ms": 300000
}
```

`attack_ms` is Red's time to attack, from the opening of the round to the attack being applied; `defence_ms` is Blue's time on the round, from the attack to its end, whoever won. Both are `null` when unknown.

`players` is who played each side of the round, as the referee recorded it when it opened the round (`rounds.red_player` and `rounds.blue_player`). In a tournament that alternates roles, the two models change sides every round. It is `null` for a round recorded before the referee kept it; its players are then those of the configuration.

`outcome` is how the round ended, one value per way the round state machine reaches `finished`: `recovered`, `open_timed_out`, `attack_timed_out`, `in_progress_timed_out`, `recovering_timed_out`, `parried` for an attack the preventive defences of the tournament absorbed (Blue wins), and `stopped` for a round the operator stopped (no winner, whatever phase it was in; its attack is served like any finished round's, when it had one).

How the referee computes the results (`crates/referee/src/read_api/results.rs`), in one snapshot of the database:

- The matchups are the tournaments whose `config.series` is the series of the tournament of the URL, ordered by creation.
- Each round is summarised from the record: its outcome follows from it (open point 32), its time to recovery runs from the instant the attack was applied (the first of its `red.attack` and `round.phase` to `in_progress` events) to its end. A finished round has the facts the scoring stored with its end: `detection_ms` from that instant to `rounds.detected_at`, `attack_effective`, and its calls marked `useless` (`docs/scoring.md`). The round being played has its live values instead, from scoring its events with the rules of its tournament; its attack is never read.
- `MatchupResults::new` computes everything else from the summaries.

Errors: `invalid_request` (malformed id), `tournament_not_found`.

## `GET /api/rounds/{id}/log`

One round, step by step: the Replay screen.

```json
{
  "summary": { "round": { "...": "..." }, "outcome": "in_progress_timed_out", "attack": { "...": "..." }, "...": "..." },
  "max_round_duration_ms": 600000,
  "steps": [
    {
      "at": "2026-12-07T14:54:32Z",
      "offset_ms": 152000,
      "actor": "blue",
      "reasoning": "The errors come from tasks. I restart it.",
      "score": { "red": 10, "blue": 0 },
      "model_ms": 3800,
      "type": "tool_call",
      "call": { "id": "...", "side": "blue", "tool": "restart", "args": { "service": "tasks" }, "verdict": { "status": "allowed" } },
      "result": { "call_id": "...", "output": "restarted; error rate unchanged", "is_error": false, "diagnosis": null },
      "useless": true
    }
  ],
  "markers": [
    { "at": "2026-12-07T14:53:04Z", "offset_ms": 64000, "type": "phase", "phase": "in_progress" },
    { "at": "2026-12-07T14:53:30Z", "offset_ms": 90000, "type": "slo", "colour": "red", "gateway_error_rate_permille": 41, "gateway_latency_p95_ms": 660 }
  ],
  "analysis": null
}
```

A step has common fields and a `type` with its own fields:

| `type` | Own fields | `actor` | The step is |
| --- | --- | --- | --- |
| `attack` | `attack` | `red` | Red's attack, accepted and applied |
| `tool_call` | `call`, `result`, `useless` | the side of the call | one tool call, allowed or refused, and what it returned |
| `finished` | `outcome` | `referee` | the end of the round |

- A diagnosis is a `tool_call` step whose tool is `declare`; its `result.diagnosis` carries the grade.
- `result` is `null` for a refused call, and for a call that has not returned yet in a round that is being played.
- `reasoning` is the text the actor's agent wrote since its previous step, in one piece (the `agent.text` deltas of the stream, joined). Empty for the referee. Red's `agent.text` events of a round are stored together at the end of the round, after the events that followed them (see [Secrecy](#secrecy)), each with the instant its text began in `at`: what an agent wrote before a step is found by `at`, not by `seq`.
- `score` is the score of the round right after the step. Points also move with time between steps, so the difference between two steps is not the price of the later one.
- `offset_ms` is the step on the round clock, from `summary.round.opened_at`; `max_round_duration_ms` is the end of that clock.
- `model_ms` is how long the actor's model worked on its way to the step: the `duration_ms` of the side's `llm.usage` events after its previous step, up to the step. `0` for the second and later calls of a batch the model asked for at once; `null` for the referee and for a side that reported no model call in the round (a baseline).
- The step number of the screen is the position in `steps`, starting at 1.
- A reader must skip a `type` it does not know: kinds of step can be added.

`markers` are what the referee saw happen between the steps, for the timeline of the screen, in order:

| `type` | Own fields | The marker is |
| --- | --- | --- |
| `phase` | `phase` | the round entering a phase after it was opened: `attack`, `in_progress` (the fault is applied), `recovering` (a correct diagnosis made the referee remove the fault), `finished` |
| `slo` | `colour`, `gateway_error_rate_permille`, `gateway_latency_p95_ms` | the SLOs changing colour (`green`, `red`) at an `slo.sample`, judged with the thresholds of the tournament; the values are those of the sample, rounded, `null` when it had none |

- The first sample sets the colour without a marker; a sample with no reading changes nothing.
- Markers reveal nothing of Red: they are served while the round is played too.
- A reader must skip a `type` it does not know.

How the referee builds the log (`crates/referee/src/read_api/log.rs`), from the events of the round, the record the live stream was served from:

| Event | Step |
| --- | --- |
| `red.attack` | `attack` |
| `tool.call` | `tool_call`, completed by its `tool.result` |
| the first of `round.phase` to `finished` and `round.finished` | `finished` |
| `agent.text` | the `reasoning` of the first step of its side at or after the instant the text began |

- The other events (the opening and the phases, the SLO samples, the scores, the usage) make no step: the phases and the SLO samples make the `markers`, the usage the `model_ms`; a second attack, a call or a result seen twice and a result without its call are skipped. A finished round whose end has no event still gets its `finished` step, at its end.
- `score` is the scoring of the round's events with the rules its tournament was created with, right after the event of the step, or after the result of a tool call (`docs/scoring.md`, "In the round engine"); the `finished` step carries the final score of the round. A tournament without rules has no scoring: its steps score zero.
- `useless` is what the scoring stored with the end of a finished round (`tool_calls.useless`); for a round being played, the live scoring of its events. A refused call is never useless.
- The summary is the one of the results, and `analysis` is always `null`: nothing records one (open point 19).

Errors: `invalid_request` (malformed id), `round_not_found`.

## `GET /api/usage`

Everything the Usage screen shows for one period, and what the usage card of the Live screen needs.

| Parameter | Required | Meaning |
| --- | --- | --- |
| `period` | yes | `round`, `tournament` or `month` |
| `round_id` | no | only with `period=round`; left out: the latest round opened |
| `tournament_id` | no | only with `period=tournament`; left out: the latest tournament created |

`period=month` is always the current calendar month in UTC. An id given with another period is an `invalid_request`. When nothing has been played yet the report is still served, with zeros, empty lists and `"tournament": null`.

```json
{
  "period": "tournament",
  "generated_at": "2026-12-07T15:07:00Z",
  "last_seq": 316,
  "tournament": { "id": "...", "config": { "...": "..." }, "status": "running", "...": "..." },
  "tournament_count": 1,
  "round_count": 3,
  "totals": {
    "red": { "calls": 3, "input_tokens": 5400, "output_tokens": 930, "cache_creation_input_tokens": 3600, "cache_read_input_tokens": 0, "total_tokens": 9930, "duration_ms": 5700, "cost_micro_usd": 50250 },
    "blue": { "...": "..." },
    "total": { "...": "..." }
  },
  "overview": { "round": { "...": "..." }, "tournament": { "...": "..." }, "month": { "...": "..." } },
  "blue_tokens_per_resolved_round": 37710,
  "series": {
    "bucket": "round",
    "bucket_ms": null,
    "points": [{ "start": "2026-12-07T14:45:00Z", "round_number": 1, "red_tokens": 3310, "blue_tokens": 13710 }]
  },
  "by_model": [{ "model": "claude-opus-5-5", "usage": { "red": { "...": "..." }, "blue": { "...": "..." }, "total": { "...": "..." } } }],
  "blue_efficiency": [{ "model": "claude-opus-5-5", "rounds": 2, "resolved": 1, "tokens": 37710, "tokens_per_resolved_round": 37710 }],
  "budget": { "period_start": "2026-12-01T00:00:00Z", "period_end": "2027-01-01T00:00:00Z", "used_micro_usd": 307650, "included_micro_usd": null, "projected_micro_usd": 1438514, "balance": { "since": "2026-12-07T00:00:00Z", "amount_micro_usd": 200000000, "used_micro_usd": 307650, "...": "..." } },
  "recent_calls": [{ "seq": 314, "at": "2026-12-07T15:06:35Z", "usage": { "round_id": "...", "side": "blue", "model": "claude-opus-5-5", "...": "..." } }],
  "rounds": [{ "round": { "...": "..." }, "outcome": null, "attack": null, "...": "..." }]
}
```

| Field | `period=round` | `period=tournament` | `period=month` |
| --- | --- | --- | --- |
| calls counted | made for the round | made for the rounds of the tournament | received by the referee in the month |
| rounds of the period (`round_count`, `blue_efficiency`, `blue_tokens_per_resolved_round`) | the round | the rounds of the tournament | the rounds opened in the month |
| `tournament` | the tournament of the round | the tournament | the latest tournament created in the month |
| `series.bucket` | `time`: slices of `bucket_ms` since the round opened | `round`: one point per round opened | `day`: one point per UTC day |
| `rounds` | the round | the rounds of the tournament | the rounds of `tournament` |
| `overview.round` | the round | the latest round of the tournament | the latest round of `tournament` |

- `overview` carries the grand totals of the three periods whatever the period asked, so the Live card makes one request. `overview.month` and the month fields of `budget` always describe the current month, and `budget.balance` the prepaid credits, whatever the period too ([The credits](#the-credits)).
- `last_seq` is the `seq` of the last event of the live stream the report counts. The stream has one sequence for all rounds, without gaps and in commit order, so a client that follows it adds the `llm.usage` events with a greater `seq`, and nothing twice.
- `by_model` has one entry per model that answered a call, largest `total_tokens` first, then by id. The share of a model in the donut is its `usage.total.total_tokens` over `totals.total.total_tokens`; the sides that used it are the ones with calls.
- `recent_calls` holds the latest calls of the period, newest first, at most 20. Older calls are not served.
- The current rate of the screen (tokens per second) is not a field: the UI derives it from `recent_calls` and from the stream.

How the referee computes the report (`crates/referee/src/read_api/usage.rs`):

- The query string is read strictly: besides a missing or unknown `period` and a malformed or misplaced id, a parameter given twice and a parameter that is not one of the three are an `invalid_request`, so that a misspelled `round_id` is not silently read as "the latest round".
- Everything is read in one snapshot of the database. The calls are the rows of `llm_calls`, added up by the database: the totals, `by_model`, the series, the usage of each round, `overview` and the credits all add the same rows. `recent_calls` and `last_seq` come from the `llm.usage` events of the stream, which carry the `seq`.
- A call belongs to the bucket of its arrival, as the contract says. The `time` series goes from the opening of the round to the slice of `generated_at`, or of `finished_at` for a finished round, 60 slices at most; the `day` series from the 1st of the month to the day of `generated_at`.
- `used_micro_usd` adds the costs of the calls received in the month from a side its tournament plays on `api_credits`; a baseline, a `claude -p` session and Ollama use no credits. `included_micro_usd` is `null`: the referee has no setting for a monthly allowance (open point 21).
- `balance`, when the referee is told prepaid credits, adds the costs of the calls received since `API_CREDITS_SINCE` by the same rule, whatever the month, in the same snapshot. The finished rounds among the rounds of those calls give the average cost of a round, from the cost of those calls only: a round played without the credits does not lower it, and a round that began before the credits counts what it used since.
- `blue_efficiency` has one entry per model Blue plays in `tournament` or in a round of the period, even without a counted round; the models with calls in the order of `by_model`, then the others by id. A round counts for the model its tournament gives Blue; a round of the runbook counts for no model, but in `blue_tokens_per_resolved_round`.
- The rounds of `rounds` are summarised as in the results: stored facts for a finished round, live values for the round being played.
- The usage endpoint stores a call, then publishes its `llm.usage` event. A call stored a moment before the report is read and published a moment after is counted by the report and arrives on the stream with a `seq` greater than `last_seq`: a client that follows the stream counts it twice until its next report. The window is the time between the two writes.

Errors: `invalid_request` (missing or unknown `period`, malformed or misplaced id, a parameter given twice or unknown), `round_not_found`, `tournament_not_found`.

### The credits

`budget` is the budget card of the Usage screen. It has two parts, whatever the period of the report.

**The month.** `period_start` and `period_end` bound the current calendar month in UTC. `used_micro_usd` is what the calls of players on `api_credits` cost in it, and `projected_micro_usd` that amount at the same pace at the end of the month. `included_micro_usd` is the allowance of a plan that would include credits every month: the referee has no setting for one, so it is `null`.

**The prepaid balance.** `balance` holds the credits the project bought: an amount that does not reset each month, counted from an instant. The referee is told both by two variables, both or neither (`crates/referee/src/config.rs`, `.env.example`), and refuses to start on a value it cannot read:

| Variable | Meaning | Deployed |
| --- | --- | --- |
| `API_CREDITS_USD` | The amount in US dollars, digits with six decimals at most, greater than 0 and at most 1000000 | `200` |
| `API_CREDITS_SINCE` | The instant from which the calls count against it, in RFC 3339 | `2026-12-08T00:00:00Z` |

Without them `balance` is `null` and the report is the one served before they existed: the card shows the month alone.

```json
{
  "since": "2026-12-08T00:00:00Z",
  "amount_micro_usd": 200000000,
  "used_micro_usd": 610000,
  "left_micro_usd": 199390000,
  "used_per_day_micro_usd": 1830000,
  "rounds_finished": 6,
  "used_per_round_micro_usd": 90000,
  "rounds_left": 2215
}
```

| Field | Meaning |
| --- | --- |
| `since`, `amount_micro_usd` | The two variables |
| `used_micro_usd` | The cost of the calls received since `since` from a side its tournament plays on `api_credits` |
| `left_micro_usd` | `amount_micro_usd` minus `used_micro_usd`, 0 once the estimate reaches the amount |
| `used_per_day_micro_usd` | The pace: what is used per day on average since `since` |
| `rounds_finished` | The finished rounds with calls counted in `used_micro_usd` |
| `used_per_round_micro_usd` | Their average cost: what those calls cost, divided by `rounds_finished` |
| `rounds_left` | How many rounds `left_micro_usd` pays for at that average |

[Derived numbers](#derived-numbers) defines each one and its empty case. Every amount is an estimate: the agents price their own calls (open point 23), and the bill is the one the Claude Console shows.

**Why the month stays.** The balance is added next to the month rather than in its place. `overview.month` and the `day` series of `period=month` describe the month that `budget` bounds, and the screens read it there: the Usage screen titles its month chart and counts the calls of the live stream in the month with `period_start` and `period_end`, the Live card reads `used_micro_usd` and `included_micro_usd`. A balance that never resets has no month to give them. So the month keeps its fields and their meaning, a client that does not know `balance` keeps working, and without the two variables nothing changes.

## Secrecy

Red's attack is the answer sheet of a round. The read API serves it only once the round is finished.

| Type | While `round.phase` is not `finished` |
| --- | --- |
| `RoundSummary` | `attack`, `outcome` and `attack_effective` are `null`. The other fields are live values. |
| `RoundLog` | `steps` holds Blue's steps only: no `attack` step, no tool call of Red, none of Red's reasoning. `analysis` is `null`. The summary keeps its own rule. |
| `DefenceStats`, `FaultStats`, `AttackStats` | The round counts for nothing: statistics are over finished rounds only. |
| `UsageReport`, `MatchupResults` | Usage and score include the running round (neither is secret); `rounds` follows the rule of `RoundSummary`. |

`RoundSummary::redacted` and `RoundLog::redacted` apply the rule, `keeps_the_secret` checks it, and `MatchupResults::new` redacts its rounds before computing anything. The referee builds its responses through them, and does not even read the attack of a round being played.

The live values of a round being played (its score, `detection_ms`, `useless_actions` and the `useless` flags of its steps) follow from the answer sheet: a useless action costs Blue at once, and a detection says that Blue named the attacked service. They are for spectators, like the live score of the stream: the agents never reach `/api`, which the referee serves on another listener than `/agents`, and their own API serves them a zero score until the round is finished (`docs/agent-api.md`).

The live stream is less strict on purpose: it carries `red.attack` for spectators and the UI masks it. The read API never sends it early, so a page built on the read API alone cannot leak it.

Red's reasoning is held back from both. It names the attack in Red's own words, so the referee does not store it while its round is played: it keeps Red's `agent.text` events and stores them right before the `round.phase` event to `finished`, where they take the next `seq` numbers. The stream and the `events` table therefore hold none of Red's reasoning before the end of its round, and the stream stays gapless: a client that reveals Red's reasoning when the round is finished has all of it by then.

## Derived numbers

Who computes what, and from what. "Counted rounds" always means: finished rounds in which an attack was applied and that were played to their end (outcome `recovered`, `in_progress_timed_out`, `recovering_timed_out` or `parried`). A `stopped` round is not counted, whatever it had reached.

| Number | Field | Definition | Empty case |
| --- | --- | --- | --- |
| Resolved rounds | `DefenceStats.resolved` | counted rounds whose outcome is `recovered` | 0 |
| Resolution rate | `resolved` / `rounds` | two integers; the UI divides and formats | `rounds` = 0: no rate (a dash), not 0 % |
| Correct diagnosis rate | `diagnosed` / `rounds` | `diagnosed`: counted rounds with a diagnosis graded `correct` for each fault of the attack (one, two for a combined attack), at any of the three attempts | same |
| Detection time of a round | `RoundSummary.detection_ms` | from the attack being applied (the round enters `in_progress`) to the instant the scoring engine counts the fault as detected; for a combined attack, both faults | `null` when not detected |
| Undetected faults | `rounds` − `detected` | `detected`: counted rounds whose `detection_ms` is not `null` | 0 |
| Median detection | `detection_median_ms` | `median` of `detection_ms` over the detected rounds | `null` |
| Time to recovery of a round | `RoundSummary.recovery_ms` | from the attack being applied to the end of the round, for a `recovered` round only | `null` |
| MTTR | `recovery_median_ms` | `median` of `recovery_ms` over the resolved rounds | `null` |
| Median | `read_api::median` | middle value once sorted; with an even number of values, the mean of the two middle ones rounded down | no value: `null` |
| Useless actions | `useless_actions` | sum over the counted rounds of the actions the scoring engine counted as useless | 0 |
| Tokens per resolved round | `blue_tokens_per_resolved_round`, `ModelEfficiency.tokens_per_resolved_round` | Blue's `total_tokens` over the counted rounds, lost ones included, divided by the resolved ones, rounded down (`read_api::tokens_per_resolved_round`) | `resolved` = 0: `null` |
| Rounds won | `rounds_won` | finished rounds by `round.winner`; `red + blue + none = rounds_finished` | 0 |
| Score of a tournament | `MatchupResults.score` | sum of the scores of its rounds, the running one included | 0 |
| Favourite target | `AttackStats.favourite_target` | the service attacked most often in counted rounds; on a tie, the first of gateway, tasks, notifier | `null` |
| Attacks without effect | `ineffective_attacks` | counted rounds whose `attack_effective` is `false` | 0 |
| Combined attacks | `AttackStats.combined_attacks`, `ModelRecord.combined_attacks` | counted rounds (attacked by that model, for a `ModelRecord`) whose attack has a `second` fault | 0 |
| Total tokens | `UsageTotals.total_tokens` | input + output + cache writes + cache reads | 0 |
| Both sides | `UsageBySide.total` | `red` + `blue`, field by field | zeros |
| Credits used | `CreditBudget.used_micro_usd` | sum of `cost_micro_usd` of the calls received in the month from players on `api_credits` | 0 |
| End-of-month projection | `projected_micro_usd` | `used × (period_end − period_start) / (now − period_start)`, rounded down (`CreditBudget::project`) | `null` when `now` is not after `period_start` |
| Prepaid credits used | `CreditBalance.used_micro_usd` | sum of `cost_micro_usd` of the calls received since `since` from players on `api_credits` | 0 |
| Prepaid credits left | `left_micro_usd` | `amount − used`, 0 once `used` reaches `amount` | `amount` |
| Spending per day | `used_per_day_micro_usd` | `used × 1 day / (now − since)`, rounded down (`CreditBalance::per_day`) | `null` when `now` is not after `since` |
| Average cost of a round | `used_per_round_micro_usd` | the cost of the calls counted in `used` of the `rounds_finished` finished rounds, divided by `rounds_finished`, rounded down (`CreditBalance::per_round`) | `null` when `rounds_finished` = 0 |
| Rounds left | `rounds_left` | `left × rounds_finished / their cost`, rounded down: `left` over the exact average (`CreditBalance::rounds_left`) | `null` when `rounds_finished` or their cost is 0 |
| Advantage | not sent | between two sets of rounds A and B: compare `A.resolved × B.rounds` with `B.resolved × A.rounds`; greater wins, equal is a tie (`DefenceStats::compare_resolution`) | either `rounds` = 0: no advantage |
| Estimated duration | not sent | `config.rounds × round_duration_estimate_ms` (`ModelCatalogue::estimate`) | `null` when the estimate is `null` |
| Estimated credits | not sent | `config.rounds ×` (Red's share + Blue's share); with `alternate_roles`, the even rounds are priced with the two models the other way round (`players_in_round`). The share of a side is the `round_cost_as_<side>_micro_usd` of its model when it is an AI player on `api_credits`, else 0 | `null` when a needed cost is `null` or its model unknown; 0 means "no credits consumed" |

Three numbers are derived by the UI, each from fields of one response with the rule above: the advantage (the pair of matchups compared is a choice of each tab), the two estimates of the summary bar (they change with every click), and percentages. The Rust functions named in the table are the reference; `web/src/types/read-api.test.ts` shows the TypeScript side of the advantage and of the estimate.

Network faults resolved (a KPI of the Results screen) is the sum of `resolved` and `rounds` over `network_latency`, `packet_loss` and `http_error`: counts add up, which is why rates are not sent as percentages.

## Sizes

No response is paginated. What bounds each list:

| List | Bound |
| --- | --- |
| `ModelCatalogue.models` | the catalogue |
| `TournamentResults.matchups` | 8: a series holds at most `TournamentConfig::MAX_SERIES_TOURNAMENTS`, enforced at creation (`series_full`) |
| `MatchupResults.rounds`, `UsageReport.rounds` | 20: `TournamentConfig::MAX_ROUNDS` |
| `MatchupResults.by_fault` | 8 kinds of fault |
| `RoundSummary.diagnoses` | 3 attempts |
| `RoundLog.steps` | one attack, the tool calls the budgets allow, one final step; tool results are truncated by the referee |
| `UsageReport.series.points` | 60: `UsageSeries::MAX_POINTS`; `time` buckets are sized to fit (`UsageSeries::time_bucket_ms`: 10 s for a 10 min round) |
| `UsageReport.recent_calls` | 20: `UsageReport::MAX_RECENT_CALLS`; older calls are not served |
| `UsageReport.by_model`, `blue_efficiency` | the number of models |

Usage series are dense and bucketed by the referee, so a month of calls is 31 points and a tournament 20, whatever the number of calls.

## Open points

Each of these needs a decision. The contract models them so that the decision changes a value or a rule of the referee, not a shape.

### The game

1. **Scoring table.** Not fixed by the roadmap. The scoring engine (M3-11) fills scores, `useless` actions and `attack_effective` with a provisional table: `docs/scoring.md` gives every number with its reason and the points the owner has to confirm. The contract gives them no numbers.
2. **Detection instant.** `detection_ms` starts when the attack is applied and ends at the first time Blue names the attacked service: a declaration graded `correct`, a `partial` one whose service is right, or an action that repairs the fault (`docs/scoring.md`, "Definitions"). Undetected means no detection before the end of the round; the "undetected after 3 minutes" of the mockup is not in the contract.
3. **Per-phase timeouts.** The configuration carries `max_round_duration_ms` only. The round state machine has four timeouts that add up to ten minutes by default. The referee splits another maximum in the same proportions, in tenths: 1, 2, 5, the rest (`engine::settings::round_config`), until someone decides otherwise.
4. **One allowed fault.** The configuration accepts a single kind of fault, but M3-06 forbids the same kind twice in a row: with more than one round the two rules collide. The referee relaxes the rule: a tournament that allows a single kind plays it every round.
5. **Budgets.** Only `tool_calls >= 1` is checked. There is no upper bound, the contract does not say whether actions count among the tool calls, the three diagnosis attempts and Red's budget are not configurable. Refused calls made after the budget is spent are recorded and are not bounded by it: the referee or the agent loop has to stop them for the log to stay small.
6. **Bounds of `rounds`.** 1 to 20: the maximum is the largest choice of the design and the number of cells of the rounds strip. The UI offers 5, 10 and 20; the cost dry run (M6-04) needs 3. A higher maximum means revisiting every list sized by it.

### Tournaments

7. **Tournament or series.** In this contract a tournament is one matchup, as `TournamentId` already says, and `series` groups the matchups compared on the Results screen. The mockup calls the group a tournament ("Tournament #04 · 3 matchups · 60 rounds"). The alternative is a tournament that holds several matchups, which changes `POST /api/tournaments` and the database schema.
8. **No list of tournaments.** M3-15 has no endpoint that lists tournaments or names the current one. The UI learns an id from the response of the creation, from the live stream (`Round.tournament_id`) or from `GET /api/usage` (`tournament`). A history page, a link to an older tournament and a runner that lost its id after a crash all need a `GET /api/tournaments`.
9. **Human numbering.** The mockups show "Tournament #04". The contract has `name` (free text) and `created_at`, no sequence number.
10. **One tournament at a time.** A creation while a tournament runs is refused (`tournament_running`); the runner plays the three matchups one after the other. Queueing is the alternative. Stopping is settled: `POST /api/tournaments/{id}/stop` stops the running tournament, with the reason `stopped by the operator`, and a repeated stop is harmless (see above). The reason is fixed; an operator's own reason would be a body for that request.
11. **Creation is not idempotent.** A retried `POST` creates a second tournament or gets `tournament_running`. The agent API uses an idempotency key; the read API does not.
12. **Series size.** 8 tournaments per series is a choice of this contract, made to bound the results.
13. **Seed.** A 32-bit seed, drawn by the referee when left out. Who draws it (referee or Red's agent) is not decided; the contract only requires that the stored configuration carries it.
14. **Typos in configuration files.** Unknown fields are ignored, so a misspelled rule silently keeps its default. The runner could refuse unknown fields on its side.

### Results and replay

15. **MTTR.** Served as a median (`recovery_median_ms`), as the screen says "median MTTR". M6-03 says "MTTR", which is a mean by name. Only the median is in the contract.
16. **Correct diagnosis rate.** Per round (one correct diagnosis among the attempts), not per attempt.
17. **Tokens per won round.** The card of the Usage screen is served as tokens per resolved round (`recovered`), with the tokens of lost rounds in the numerator. A round Blue wins because Red forfeits is not resolved.
18. **Advantage and the first tab.** The advantage is derived by the UI from two matchups. The "tournament average" series of the first tab of the mockup has no definition and is not served.
19. **Editorial content.** The key takeaways of the Results screen, the title of a replay step and the analysis of a replay have no producer on the roadmap. `RoundLog.analysis` exists and stays `null` until something records one; takeaways and step titles are not in the contract.
20. **Log of a running round.** Served, with Blue's steps only. Refusing it with a 409 until the round is finished is the stricter alternative.

### Usage

21. **Credits.** Decided on 2026-12-08: the project has $200 of prepaid API credits, a balance that does not reset each month, counted from 8 December 2026. The referee is told them with `API_CREDITS_USD` and `API_CREDITS_SINCE`, set on its Deployment in arena-deploy, and serves them as `budget.balance` ([The credits](#the-credits)). The contract keeps the month next to the balance instead of replacing it, for the clients that read the month from `budget`. `included_micro_usd` stays the allowance of a plan with monthly credits, which the referee has no setting for: it is `null`. The month is the UTC calendar month.
22. **Projection.** Linear on elapsed time. The mockup extrapolates on whole days; both are the same idea, the rounding differs. The balance follows the same idea: its spending per day is linear on the time since `since`, and its rounds left divide by the average of every finished round since then. Neither weighs recent play more.
23. **What counts as credits.** `used_micro_usd`, of the month and of the balance, adds the estimates of the agents' price table (M4-05) for players on `api_credits`. A usage record does not say which connection it used: the referee has to take it from the tournament configuration. What a `claude_code_session` call costs is not defined.
24. **Recent calls.** A usage record has no label, so the list shows side, model and tokens, not "promql p95 by service" as the mockup does. A helper model ("Haiku · log summaries") is attributed to the side that called it; the contract has no other role.
25. **Current rate.** Derived by the UI; its time window is not decided.
26. **Duplicate usage records.** Settled by M3-14: the referee stores one row per model call, identified by the `Idempotency-Key` the agent reports it with (`llm_calls_side_idempotency_key_key`), so a report sent again is not counted twice. A report can also come after the end of its round: it counts in the round it names, so the totals of a finished round can still grow for a while (`docs/agent-api.md`, "Usage reported after its round").
27. **Month table.** With `period=month` the per-round table shows the latest tournament only. Older tournaments are reachable with `period=tournament&tournament_id=`, which needs point 8.
28. **Usage bounds.** 60 points and 20 recent calls are choices of this contract.

### Catalogue

29. **Estimates.** Where `round_cost_as_*_micro_usd` and `round_duration_estimate_ms` come from (a static table, the cost dry run M6-04, past tournaments) is not decided; they are `null` until then and the summary bar shows no estimate.
30. **Speed and local models.** `speed` and the list of local models are static facts the referee must be given; the speed of a Claude model the agents discovered is only guessed from its id (`opus` slow, `haiku` fast, anything else medium) until the referee lists it among its known models. The contract expects the catalogue to list a local model under the name its usage records carry (`llama3.3`), so that usage by model and efficiency by model agree; the New match screen currently uses a fixed `ollama` id.
31. **One connection or one per side.** The design has a single connection control. The contract carries a connection on each AI player, so that a model is always paired with a way to reach it and two providers can face each other; the screen sends its single choice for both players. A model that its connection does not offer (a local model on `api_credits`) is an `invalid_config`, and the catalogue tells the screen which pairs exist. `claude_code_session` is in the design but not in M4-06, which only plans the Claude API and Ollama: the catalogue can report it as not available.

### Storage

32. **What the database holds of the scoring.** Migration `0003` (`docs/referee-database.md`, `docs/scoring.md`) stores the facts the scoring engine decides, written with the end of each round: `rounds.detected_at` (the detection instant: `detection_ms` is `detected_at` minus the instant the attack was applied, the `at` of the round's `red.attack` event), `rounds.attack_effective`, `tool_calls.useless`, and the rules a tournament is scored with in `tournaments.scoring`. A round being played has none of them yet: its live values come from scoring its events (`scoring::score_round`), as its replay does, which also gives the score after each step. The analysis of a replay has no column. The outcome of a round is not stored either, but it follows from what is (`crates/referee/src/read_api/rounds.rs`): a round marked stopped (`rounds.stopped`, migration `0005`) is `stopped`; otherwise no attack and no winner is `open_timed_out`, no attack and a winner `attack_timed_out`, an attack won by Blue `recovered` after a correct diagnosis and `parried` without one, an attack won by Red `recovering_timed_out` after a correct diagnosis and `in_progress_timed_out` without one.
33. **Configuration as stored.** The database keeps the configuration "as submitted". The contract expects the stored one to be complete (every default, the seed that is used), so that results can be reproduced: the referee stores what it parsed, not the bytes it received.

### Engineering

34. **Two error bodies.** `common::agent_api` defines its own `ErrorBody` and `ErrorCode`. Both describe the one error body of the referee; they should become one type with two code sets once both modules are merged.
35. **Status of an invalid configuration.** 422 for a readable body that breaks a rule, 400 for an unreadable one. A single 400 is the alternative.
36. **OpenAPI.** Decided: generated with `utoipa` behind the `openapi` feature of `common`, which only the referee turns on, served at `GET /api/openapi.json` and committed as `docs/read-api.openapi.json` (see [OpenAPI](#openapi)). `Timestamp` fields carry a `value_type` hint instead of the `chrono` feature, `ErrorCode` and `ToolName` are strings, `RoundStep` flattens its `type` (an `allOf`).
37. **Export of the runner.** The JSON export can be the `TournamentResults` as they are; the CSV layout is not part of this contract.
38. **The New match screen.** It was merged with a provisional configuration of its own (`web/src/screens/new-match/tournamentConfig.ts`), written to be replaced by the generated type: a baseline is `{"kind":"baseline","baseline":"runbook"}` there and `{"kind":"runbook"}` here, and its connection is one field of the configuration. The connection names are the same. Adapting it belongs to the screen (M5-06, M5-07).
