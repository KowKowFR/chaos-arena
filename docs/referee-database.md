# Referee database

The referee keeps everything it records in PostgreSQL: tournaments, their
rounds, Red's attacks and the faults they put in the cluster, every tool call
and its verdict, Blue's graded diagnoses, the usage of every model call, the
answers given to the agents' idempotency keys and the events of the live
stream. The round engine (`crates/referee/src/engine/`) keeps nothing else: a
referee that restarts resumes the game from these tables.

- Migrations: `crates/referee/migrations/`, embedded in the binary and applied
  at startup.
- Typed queries: `crates/referee/src/db/`, one module per table.
- Tests against a real PostgreSQL: `crates/referee/tests/postgres.rs`.

Update this document in the pull request of every migration.

## Which database

The referee owns its database. It must not share one with the `tasks` service
of the target application: both record their migrations in a
`_sqlx_migrations` table, and each would refuse to start on the history of the
other.

| Where | `DATABASE_URL` of the referee |
| --- | --- |
| Local development | `postgres://arena:arena@127.0.0.1:5432/referee`, given by `just dev`. `just db-up` creates the `referee` database on the development server, next to `arena`, which belongs to `tasks`. |
| Cluster (M3-16) | A database named `referee`, reserved for the referee, from a secret. Never the `arena` database of `tasks`, and preferably not its server: that one is part of the playground Red attacks. |
| Tests | The `DATABASE_URL` of the test run. Every test creates a schema of its own and works there, so it can point at any database, shared or not. |

Startup, in this order: read the configuration, take the listening address,
connect to PostgreSQL, apply the pending migrations, serve. The process exits
with an error naming the step when the server is unreachable (`cannot connect
to PostgreSQL`, within 10 s) or when a migration fails (`cannot apply the
database migrations`). A migration runs in a transaction: it is applied
entirely or not at all. Several referees starting together are safe: the
migrations take a lock in the database.

## Conventions

| Subject | Choice | Why |
| --- | --- | --- |
| Closed vocabularies of `common` (phase, side, fault kind, service, verdict, refusal reason, tool category, outcome, event name) | `text` holding the wire name, limited by a named `CHECK` | The value in the database is the value in the JSON and in `as_str()`, so SQL reads like the API. Adding, renaming or removing a value is one transactional migration (`DROP CONSTRAINT`, `ADD CONSTRAINT`). A native `ENUM` cannot lose a value, cannot use a new one in the transaction that adds it, and needs a cast in every query. |
| Open vocabularies (tool name, model) | `text` without a check | A call to a tool that does not exist is recorded and refused; a model can be any provider's or a local one. |
| Data whose shape belongs to the code (tournament configuration, tool arguments, event payload) | `jsonb` | The configuration type is not final, tool arguments have one schema per tool, and the ten event payloads are already a JSON contract. `jsonb` is validated and can be queried (`data->>'phase'`). |
| Identifiers | `uuid`, assigned by the referee, no default | One place creates ids; `llm_calls` has no id in the domain and uses an identity column. |
| `u32` | `bigint` with a `0..4294967295` check | Every value fits. |
| `u64` | `bigint`, `>= 0` | Values above `i64::MAX` (9.2 × 10^18) are rejected by the code with `DbError::OutOfRange` before anything is written. |
| `u8`, `i32` | `smallint`, `integer` | Every value fits. |
| Money | `bigint` in millionths of a US dollar (`cost_micro_usd`) | Integer sums are exact: a total is the sum of its calls. |
| Instants | `timestamptz` | An absolute instant; every connection of the referee uses the UTC time zone, so `date_trunc('month', now())` is a UTC month. Precision is the microsecond: extra digits are dropped when a value is stored. |
| Names | Every constraint and index is named: `<table>_<columns>_check`, `_key`, `_fkey`, `_idx`, `_pkey` | A migration can drop them by name, and the code can map a violation to an API error with `DbError::constraint()`. |
| Deletion | Every foreign key is `ON DELETE CASCADE` | A tournament owns its rounds and a round owns its records: deleting a tournament (a dry run) leaves no orphan. Nothing deletes rows in normal operation. |

Three things PostgreSQL cannot hold, whatever the column:

- The character U+0000 in `text` or `jsonb`. The insert fails. Whatever
  produces free text (tool outputs in M3-07, agent text in M3-13) must remove
  it first. The arguments of a tool call and a tool name outside the
  catalogue (M3-09) are recorded with every U+0000 written `\u{0}`, as the
  tool outputs escape it (`tools::storable_args`, `tools::storable_tool`).
- More than microseconds in an instant (see above).
- The spelling of a JSON number. `jsonb` keeps its value: `1e16` comes back
  as `10000000000000000`. The referee parses numbers exactly (`serde_json`
  with `float_roundtrip`), so an `f64` read back is bit for bit the one that
  was written, and an event replayed from the database serializes to the same
  bytes as when it was sent live.

## Tables

```
tournaments ─< rounds ─┬─ attacks      (one per round)
                       ├─< injections   (one pending per round at most)
                       ├─< tool_calls ─── diagnoses (one per declare call)
                       ├─< diagnoses    (three per round at most)
                       ├─< llm_calls
                       ├─< idempotency_keys
                       └─< events       (numbered by event_seq)
```

### `tournaments`

| Column | Type | Notes |
| --- | --- | --- |
| `id` | `uuid` | Primary key (`TournamentId`). |
| `config` | `jsonb` not null | The configuration as submitted. No constraint on its shape. |
| `created_at` | `timestamptz` not null | Default `now()`. |
| `ended_at` | `timestamptz` | Null while the tournament runs. |
| `stop_reason` | `text` | Why it ended before its last round; null when it runs or was played to the end. |
| `scoring` | `jsonb` | The rules the tournament is scored with (`scoring::ScoringRules`: the scoring table and the SLO thresholds), written when it is created; null for a tournament recorded without (migration `0003`). |

- `tournaments_stop_reason_check`: a stop reason only on an ended tournament.
- `tournaments_scoring_check`: the rules are a JSON object.
- Running: `ended_at IS NULL`. Completed: `ended_at` set, no reason. Stopped:
  both set. There is no status vocabulary to keep in sync.
- The score of a tournament is the sum of the scores of its rounds, the one
  being played included (`rounds::tournament_score`); it is not stored.
- A tournament is scored with its `scoring` to its end, a restart of the
  referee included, and its rounds can be scored again identically from
  their events (`tournaments::find_scoring`, `docs/scoring.md`).

Written by the round engine on `POST /api/tournaments`
(`tournaments::create`: the configuration as the engine runs it, every
default and the seed of a random Red filled in, so that it reads back as a
`TournamentConfig`), and ended by it (`tournaments::end`: finished, or stopped
with the reason, for instance when green is not reached between two rounds,
or `stopped by the operator` on `POST /api/tournaments/{id}/stop`; a stop in
the middle of a round ends the tournament in the transaction that finishes
the round).
Read by the engine at startup to resume (`tournaments::running`, newest
first: the referee runs one at a time and stops any older one it finds), by
M3-15, and by M6-01: an interrupted tournament is one with `ended_at IS NULL`,
and its position is its last round. `tournaments::count_in_series` bounds a
series (`config->>'series'`).

### `rounds` (`common::Round`)

| Column | Type | Notes |
| --- | --- | --- |
| `id` | `uuid` | Primary key (`RoundId`). |
| `tournament_id` | `uuid` not null | References `tournaments`. |
| `number` | `bigint` not null | Position in the tournament, from 1. |
| `phase` | `text` not null | `open`, `attack`, `in_progress`, `recovering`, `finished`. |
| `red_score`, `blue_score` | `integer` not null | Signed: penalties can go below zero. |
| `winner` | `text` | `red`, `blue` or null. |
| `opened_at` | `timestamptz` not null | |
| `finished_at` | `timestamptz` | |
| `phase_since` | `timestamptz` not null | When the round entered its current phase (migration `0002`). |
| `detected_at` | `timestamptz` | When the scoring counts the fault as detected: the first time Blue named the attacked service; for a combined attack, when its last fault was detected. Written with the end of the round; null before, and when Blue never did (migration `0003`). |
| `attack_effective` | `boolean` | Whether the attack breached the SLOs long enough to count. Written with the end of the round; null before, and for a round without an attack (migration `0003`). |
| `stopped` | `boolean` not null | Whether the round ended because the operator stopped its tournament while it was played: the outcome `stopped` of the read API, which nothing else stored tells apart from a timeout. Default `false`; set in the transaction that finishes the round and ends its tournament (`rounds::mark_stopped`, migration `0005`). |
| `red_player`, `blue_player` | `jsonb` | Who played each side, as the engine assigned them when it opened the round: the JSON of `RedPlayer` and `BluePlayer` (`common::read_api`). In a tournament that alternates roles, the two models swap sides every round. Written in the transaction that inserts the round (`rounds::record_players`); null for rounds stored before migration `0006`, whose players are those of the configuration. |

- `rounds_tournament_number_key`: unique `(tournament_id, number)`. Also the
  index for "the rounds of a tournament in order" and "its last round".
- `rounds_number_check`, `rounds_phase_check`, `rounds_winner_check`.
- `rounds_finished_at_check`: `finished_at` is set exactly when the phase is
  `finished`.
- `rounds_winner_finished_check`: a winner only on a finished round. A
  finished round without a winner is allowed.
- `rounds_phase_since_check`: a phase does not start before its round.
- `rounds_detected_at_check`, `rounds_attack_effective_check`: the facts of
  the scoring only on a finished round, and no detection before the
  opening.
- `rounds_stopped_check`: a stopped round is finished and has no winner.
- `rounds_players_check`: both players or neither.

Written by the round engine with the state machine (M3-03): `rounds::insert`
opens a round (its `phase_since` is its opening, or its end when it is stored
finished), `rounds::set_phase` moves a round that is not finished,
`rounds::set_score` records the score so far while it is played (M3-11),
and `rounds::finish` ends it with its winner and its final score, in the
transaction where `rounds::record_facts` writes `detected_at` and
`attack_effective` and `tool_calls::mark_useless` flags the useless actions.
`rounds::find_facts` reads the facts back. The `detection_ms` of the read
API is `detected_at` minus the instant the attack was applied, the `at` of
the round's `red.attack` event. The schema does not check transitions: that
is the state machine. `phase_since` is stored with the phase because the timeout of
a phase runs from it: a referee that restarts finds the deadline where it
was. The events say the same (the `at` of the last `round.opened` or
`round.phase` of the round), but an event is published after its row is
committed and can be missing after a crash; the column cannot.

### `attacks` (`common::Attack`)

| Column | Type | Notes |
| --- | --- | --- |
| `round_id` | `uuid` | Primary key, references `rounds`. |
| `kind` | `text` not null | One of the eight fault kinds. |
| `target` | `text` not null | `gateway`, `tasks`, `notifier`. |
| `intensity` | `bigint` | Null for the kinds without a parameter. |
| `justification` | `text` not null | |
| `second_kind` | `text` | The kind of the second fault of a combined attack (`Attack::second`); null for an attack of one fault, which every attack stored before migration `0007` is. |
| `second_target` | `text` | Its service; null exactly when `second_kind` is. |
| `second_intensity` | `bigint` | Its intensity; null for a kind without a parameter, and without a second fault. |
| `created_at` | `timestamptz` not null | Default `now()`. |

- `attacks_pkey`: **one attack per round**. A second insert fails; M3-06 maps
  it to a conflict.
- `attacks_kind_check`, `attacks_target_check`, `attacks_intensity_check`,
  and for the second fault `attacks_second_kind_check`,
  `attacks_second_target_check`, `attacks_second_intensity_check`;
  `attacks_second_check`: its kind and its target are set together, its
  intensity only with them, and its kind is not the one of the first fault
  (migration `0007`).
- "Same kind not twice in a row" compares two rows and stays in M3-06. The
  kinds of the previous round, both of a combined attack, are one indexed
  lookup:

  ```sql
  SELECT a.kind, a.second_kind FROM rounds r JOIN attacks a ON a.round_id = r.id
  WHERE r.tournament_id = $1 AND r.number = $2 - 1
  ```

- This table is the hidden answer sheet: nothing that serves Blue may read it
  before the round is finished.
- No index on `kind`: the per-kind aggregations of M6-03 read every row.
- Written by M3-06 when an attack is accepted, in one transaction with the
  move of its round to `in_progress` and Red's idempotency key. Read by the
  engine to grade the diagnoses, by `attacks::kinds_of_round` for "same kind
  not twice in a row", and by `attacks::history` for Red's briefing (its
  attacks in the finished rounds of the tournament, with the grade of Blue's
  last diagnosis and the winner).

### `injections` (`faults::Injection`)

| Column | Type | Notes |
| --- | --- | --- |
| `id` | `bigint` identity | Primary key; insertion order. |
| `round_id` | `uuid` not null | References `rounds`. |
| `injection` | `jsonb` not null | The `Injection`: round, target, fault, and what removing it restores (the previous replicas, the previous value of a variable). |
| `created_at` | `timestamptz` not null | Default `now()`. |
| `removed_at` | `timestamptz` | When the referee removed the fault or made sure nothing was left of it; null while it may still be in the cluster. |

- `injections_round_pending_key`: unique `(round_id, second)` where
  `removed_at IS NULL`, `second` being `injection->>'second'` (absent reads
  as `false`). A round has at most two faults that may be in the cluster:
  the first fault of its attack and, for a combined attack, the second one
  (migration `0007`; one per round before). An attack whose faults failed to
  apply leaves removed rows, and the next attempt adds its own.
- `injections_injection_check`: a JSON object.

A fault is planned, **stored here, then applied**: whatever happens after (a
failed request, a crash), the referee can find what it may have left and take
it away. `injections::pending` is what the engine sweeps at startup and after
a failed removal; `injections::mark_removed` closes the rows of a round, in
the transaction of the correct diagnosis that names its last fault, or after
the cleanup of a round; `injections::mark_one_removed` closes the row of one
fault of a combined attack, in the transaction of the correct diagnosis that
names it while the other stays. Both faults of a combined attack are stored
in one transaction before either is applied. It names the fault:
nothing that serves Blue may read this table.

### `idempotency_keys`

| Column | Type | Notes |
| --- | --- | --- |
| `side` | `text` not null | `red`, `blue`. |
| `key` | `uuid` not null | The `Idempotency-Key` of the request. |
| `round_id` | `uuid` not null | References `rounds`: the round the request was about. |
| `request` | `text` not null | What identifies the request: `POST <path> <body as the referee read it>`. |
| `status` | `smallint` not null | The HTTP status of the answer. |
| `body` | `jsonb` | The answer as it was sent; null for an answer without a body (204). |
| `created_at` | `timestamptz` not null | Default `now()`. |

- `idempotency_keys_pkey`: `(side, key)`. Keys are scoped by side and kept as
  long as their round.
- `idempotency_keys_status_check`: 200 to 299. Only answers that were given
  are stored: a request that failed is processed again when it is retried.
- `idempotency_keys_side_check`, `idempotency_keys_round_id_fkey`.

The contract is `docs/agent-api.md` ("Idempotency and retries"): a key seen
with the same request returns the stored answer, with another request
`idempotency_key_reused`. A key is written **in the transaction of the record
its request produced** (the attack, the tool call, the usage of a model
call), so that a crash cannot leave one without the other; a refused attack,
which changes nothing else, is a row of its own. The engine serves one
request at a time, so two requests with the same key are answered one after
the other.

The key of a tool call that the engine allows is written before the call
runs, with the answer a replay gets if the result is lost (an `is_error`
result), and that answer is replaced once by the call's own, in the
transaction of its end (`idempotency_keys::replace`, which only replaces the
answer of the same request). While the call runs, the same request waits for
it in the engine; after a crash, it gets the lost result.

### `tool_calls` (`common::ToolCall`, `common::ToolResult`)

| Column | Type | Notes |
| --- | --- | --- |
| `id` | `uuid` | Primary key (`ToolCallId`). |
| `round_id` | `uuid` not null | References `rounds`. |
| `side` | `text` not null | `red`, `blue`. |
| `tool` | `text` not null | The name the agent asked for; not limited to the catalogue. |
| `kind` | `text` | `observation`, `action`, `diagnosis`; null for a name outside the catalogue. Derived from `tool` when the call is stored, never read back into the domain type. |
| `args` | `jsonb` not null | A JSON object. |
| `verdict` | `text` not null | `allowed`, `refused`. |
| `refusal_reason` | `text` | One of the six `RefusalReason`. |
| `refusal_message` | `text` | |
| `called_at` | `timestamptz` not null | Default `now()`. |
| `output` | `text` | The result, set once when an allowed call returns. |
| `is_error` | `boolean` | |
| `completed_at` | `timestamptz` | |
| `useless` | `boolean` not null | Whether the scoring counted the call as a useless action: an allowed action of Blue that does not repair the fault of the round. Default `false`; set with the end of the round (migration `0003`). |

- `tool_calls_refusal_check`: a refused call has a reason and a message, an
  allowed call has neither.
- `tool_calls_useless_check`: only an allowed action can be useless.
  `tool_calls::useless_of_round` lists them in the order they were made.
- `tool_calls_result_check`: the three result columns are set together, and
  only on an allowed call. `tool_calls::record_result` writes them once: a
  second result is not recorded.
- `tool_calls_side_check`, `tool_calls_kind_check`, `tool_calls_args_check`,
  `tool_calls_verdict_check`, `tool_calls_refusal_reason_check`.
- `tool_calls_id_round_key`: unique `(id, round_id)`, the target of the
  foreign key of `diagnoses`.
- `tool_calls_round_side_idx` on `(round_id, side)`: the budgets of M3-08 and
  M3-09 are counts on it.

  How the tools endpoint (M3-09) writes it: a call refused by the guardrails
  is one row, with its key, in one transaction. A call allowed is a row
  **without a result, written before the call runs**, with its key; it counts
  against the budgets from then on. When the call returns, one transaction
  writes its end and replaces the answer of its key: its result
  (`tool_calls::record_result`), or its refusal by the tool from what it read,
  such as a pod that does not exist (`tool_calls::refuse`, which only changes
  an allowed call without a result). An allowed row without a result is a
  call that runs, or one whose result was lost when the referee stopped.

  ```sql
  -- Calls of a side in a round (budget: 30).
  SELECT count(*) FROM tool_calls WHERE round_id = $1 AND side = $2
  -- Actions Blue used in a round (limit: 4).
  SELECT count(*) FROM tool_calls
  WHERE round_id = $1 AND side = 'blue' AND kind = 'action' AND verdict = 'allowed'
  ```

  Which calls count against a budget is the guardrails' decision. Counting
  then inserting is not atomic by itself: two concurrent calls of one side
  must be serialized by the caller, for instance with
  `SELECT ... FROM rounds WHERE id = $1 FOR UPDATE` in the same transaction.

### `diagnoses` (`common::GradedDiagnosis`)

| Column | Type | Notes |
| --- | --- | --- |
| `round_id` | `uuid` not null | References `rounds`. |
| `attempt` | `smallint` not null | 1 to 3. |
| `tool_call_id` | `uuid` not null | The `declare` call the attempt was submitted as. |
| `service` | `text` not null | What Blue declared. |
| `kind` | `text` not null | |
| `outcome` | `text` not null | `correct`, `partial`, `wrong`. |
| `attempts_left` | `smallint` not null | |
| `created_at` | `timestamptz` not null | Default `now()`. |

- `diagnoses_pkey`: `(round_id, attempt)`. With `diagnoses_attempt_check`
  (**1 to 3**) a round has at most three attempts, each recorded once.
- `diagnoses_attempts_left_check`: between 0 and `3 - attempt`.
- `diagnoses_one_correct_per_round_key`: unique `(round_id)` where the outcome
  is `correct`. A correct diagnosis ends the investigation.
- `diagnoses_tool_call_id_key` and `diagnoses_tool_call_fkey`
  `(tool_call_id, round_id)`: one diagnosis per `declare` call, and both
  belong to the same round.
- `diagnoses_service_check`, `diagnoses_kind_check`,
  `diagnoses_outcome_check`.

On the event stream a diagnosis is a `declare` tool call whose result carries
the grade, and the table follows: M3-10 stores the `declare` call in
`tool_calls`, then `tool_calls::record_result` writes its result and the
diagnosis in one statement, in one transaction with Blue's idempotency key
and, for a correct diagnosis, the move of the round to `recovering` and the
removal of its fault. A refused `declare` (attempts exhausted, call budget
spent) is a row of `tool_calls` only. The number of attempts used in a round
is `diagnoses::count_for_round`; what a side used of its budget is
`tool_calls::used`.

### `llm_calls` (`common::LlmUsage`)

| Column | Type | Notes |
| --- | --- | --- |
| `id` | `bigint` identity | Primary key; insertion order. |
| `round_id` | `uuid` not null | References `rounds`: the round the call was made for. |
| `side` | `text` not null | |
| `idempotency_key` | `uuid` not null | The `Idempotency-Key` the call was reported with: its identity (migration `0004`). |
| `model` | `text` not null | |
| `input_tokens`, `output_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens` | `bigint` not null | `>= 0`. The four counts do not overlap. |
| `duration_ms` | `bigint` not null | `>= 0`. |
| `cost_micro_usd` | `bigint` not null | `>= 0`. The agent's estimate, as it was sent. |
| `created_at` | `timestamptz` not null | When the referee received the report, given by the engine: also the `at` of its `llm.usage` event. |

- `llm_calls_side_idempotency_key_key`: unique `(side, idempotency_key)`.
  **One row per model call**: a report sent again cannot make a second row,
  whatever path it takes. Keys are scoped by side, as in `idempotency_keys`.
- `llm_calls_round_side_idx` on `(round_id, side)`: usage of a round, and of a
  tournament through `rounds_tournament_number_key`.
- `llm_calls_created_at_idx`: usage of a period.
- `llm_calls_round_id_fkey`: a report for an unknown round is refused.

Written by M3-14 for `POST /agents/usage`, through the engine
(`GameStore::record_usage`): the row (`llm_calls::insert`) and the answer to
its key in `idempotency_keys` (status 204, no body) in one transaction, the
answer first. A repeat with the same body is answered from `idempotency_keys`
and writes nothing; with another body, or with a key the side used for
another request, it is refused. The row is written in every phase, also
after its round finished: a late report counts in the round it names, and in
the month it was received.

Totals are never stored, so "usage totals per round match the sum of calls"
(M3-14) holds by construction: `llm_calls::totals_for_round` adds the rows of
a round up per side, in one statement, into a `UsageBySide`. `sum()` of a
`bigint` is a `numeric`: cast it back, and bound it, since a sum of values
that each fit can exceed the largest `bigint`.

```sql
-- GET /api/usage?period=round (llm_calls::totals_for_round, per side)
SELECT side, count(*) AS calls,
       LEAST(sum(cost_micro_usd), 9223372036854775807)::bigint AS cost_micro_usd
FROM llm_calls WHERE round_id = $1 GROUP BY side
-- per model:         GROUP BY side, model
-- period=tournament: JOIN rounds r ON r.id = llm_calls.round_id WHERE r.tournament_id = $1
-- period=month:      WHERE created_at >= date_trunc('month', now())
```

`db::read_api::call_groups` is that query for the read API, grouped by round,
side and model.

The row is committed before its `llm.usage` event is published, as for
every record (see `events` below): for a moment a call is in `llm_calls` and
not on the stream yet, and if the referee stops in that moment, or the bus
cannot store the event, the event is lost while the row stays. The rows are
the source of the totals; the events carry each call once, with the `seq` and
the instant of the stream. A report that counts the rows and gives the
`last_seq` of the stream can therefore count a call whose event comes after
that `seq`, until its next refresh.

### `events` (`common::Event`) and `event_seq`

| Column | Type | Notes |
| --- | --- | --- |
| `seq` | `bigint` | Primary key. Assigned by the database. |
| `at` | `timestamptz` not null | When the event happened, given by the referee. |
| `round_id` | `uuid` not null | References `rounds`. |
| `type` | `text` not null | The dotted event name, one of the ten. |
| `data` | `jsonb` not null | The payload, as on the wire. |

- `events_pkey`: "everything after `seq` N" is a range scan,
  `WHERE seq > $1 ORDER BY seq LIMIT $2` (`events::list_after`).
- `events_round_seq_idx` on `(round_id, seq)`: the log of a round in stream
  order (`GET /api/rounds/{id}/log`).
- `events_type_check`. A new event in `common` needs a migration that extends
  it.

`event_seq` is one row, `last_seq`, the last number given.

#### How `seq` is assigned

A `BEFORE INSERT` trigger on `events` (`events_assign_seq`) increments
`event_seq.last_seq` and gives the new value to the row. The update locks the
single row of `event_seq` until the inserting transaction ends, so only one
transaction at a time holds a number that is not committed yet:

- **Commit order.** A writer gets `N + 1` only after the writer of `N` has
  committed or rolled back. Whenever an event is visible, every event with a
  smaller `seq` is visible too: a client that asks for everything after the
  last `seq` it saw never misses an event that committed late. A plain
  sequence or identity column does not give this: it numbers at insert time,
  and a slow transaction can commit `N` after a reader has already seen
  `N + 1`.
- **No gaps.** A rolled back or refused insert rolls the counter back with it.
  Numbers start at 1 and are consecutive; only deleting a tournament removes
  some, and the counter never goes back.
- **Not bypassable.** The trigger overrides whatever `seq` the insert gives,
  and it holds for any number of writers, connections or referee processes.

What the event bus (M3-13) must respect in return:

1. Append events in short transactions. The lock is held until the
   transaction ends: never append an event and then wait for the cluster or a
   model in the same transaction.
2. Keep the default `READ COMMITTED` isolation for the transactions that
   append. Under `REPEATABLE READ` or `SERIALIZABLE` a concurrent append fails
   with a serialization error instead of waiting.
3. Broadcast an event after its transaction committed, and in `seq` order.
   The database orders what is stored, not what the process sends afterwards:
   two tasks that each append then broadcast can broadcast in the other
   order. One task that owns "append, then broadcast" keeps both identical.
4. Broadcast the event `events::append` returns, not its input: it carries
   the assigned `seq` and the stored instant.

The bus (`crates/referee/src/bus/`) does all four: one task appends each
event in a statement of its own, then sends what `events::append` returned to
the subscribers of `GET /api/live`. **Everything else publishes through it**
(`state.events.publish(round_id, at, payload)`, `state.events.text(..)` and
`state.events.text_chunk(..)` for the agents' reasoning) and never calls
`events::append` itself: an event appended behind the bus is stored but not
sent, and spectators only get it from the table when the next event is
published. The price is that an event is not in the transaction of the row it
reports: write the row, commit, then publish.

`agent.text` rows hold the agents' reasoning batched every 100 ms. Red's of a
round are appended only at its end, right before its `round.phase` row to
`finished`: the table never holds Red's reasoning while its round is played.
For those rows `seq` is the order of the stream and `at` the instant the text
began, earlier than the `at` of rows with smaller numbers.

The live endpoint reads the table with `events::list_after`, and finds where
a client without a position starts with `events::newest_round_opened_seq`
(the round being played, from its `round.opened`). `events::newest_seq` tells
a position from another history, ahead of everything stored, from a real one.

Events are for spectators and carry Red's answer sheet (`red.attack`): never
serve this table to Blue.

## What each issue reads and writes

| Issue | Writes | Reads |
| --- | --- | --- |
| M3-03 Round state machine, through the engine | `rounds` (phase, `phase_since`, end) | `rounds` |
| M3-06 Red attack | `injections`, `attacks`, `idempotency_keys` | `attacks` of the previous round and Red's history |
| M3-07 to M3-09 Tools and guardrails | `tool_calls` (every verdict, then the result or the refusal of the tool), `idempotency_keys` (the answer replaced when the call returns) | `tool_calls::used`, the stored answers |
| M3-10 Diagnosis | `tool_calls` (the `declare` call), `diagnoses`, `idempotency_keys`; `rounds` and `injections` on a correct one | `attacks`, `diagnoses` |
| M3-11 Scoring, through the engine | `tournaments.scoring` at creation; `rounds` (the score so far, then the final score with `detected_at` and `attack_effective`), `tool_calls.useless` | `events` of the round, `tournaments.scoring` to resume, `rounds` (the tournament total) |
| M3-12 Cleanup | `injections` (`removed_at`), `tournaments` (`ended_at`, `stop_reason`) | `injections` pending |
| M3-13 Event bus | `events`, for every other issue | `events` after a `seq`, the newest `seq`, the newest `round.opened` |
| M3-14 Usage ingestion | `llm_calls` (with the key of the call), `idempotency_keys` (204, no body) | `rounds` (that the round exists), `idempotency_keys` |
| M3-15 Read API | `tournaments` (through the engine) | every table, through `db::read_api` and in one read-only `REPEATABLE READ` snapshot per response; Red's attack of finished rounds only |
| The engine at startup | `tournaments` (ends what it cannot resume), `injections` (sweeps) | the running tournament, its last round, `injections` pending, budgets |
| M6-01 Runner | | `tournaments`, `rounds` to resume |
| M6-03 Aggregation | views on top of these tables, in a new migration | |

## Using the queries

```rust
use referee::db::{attacks, rounds};

// One statement on the pool.
attacks::insert(&state.db, round_id, &attack).await?;

// Several statements that must succeed together.
let mut tx = state.db.begin().await?;
rounds::insert(&mut *tx, &round).await?;
attacks::insert(&mut *tx, round.id, &attack).await?;
tx.commit().await?;

// Events go through the bus, once the rows they report are committed.
let event = state.events.publish(round.id, at, EventPayload::RedAttack(attack)).await?;
```

- A new query goes in the module of its table, as a function that takes the
  executor first and speaks `common` types.
- Queries are checked when they run, not when the crate is built: every new
  query needs a test in `tests/postgres.rs`.
- A constraint violation is `DbError::Database`; `error.constraint()` gives
  the constraint name from this document.
- `AppState.db` is a `PgPool`. Unit tests get a pool that points at nothing
  (`test_support::state`); code that queries is tested against PostgreSQL.

## Adding a migration

1. Add `crates/referee/migrations/<NNNN>_<what_it_does>.sql` with the next
   number (`0002_...`). Never edit a migration that has been merged: the
   referee refuses to start when the content of an applied migration changed.
2. Write it so that it can run on a database that holds data, in one
   transaction (the default). Name every constraint and index.
3. To change a vocabulary:

   ```sql
   ALTER TABLE rounds DROP CONSTRAINT rounds_phase_check;
   ALTER TABLE rounds ADD CONSTRAINT rounds_phase_check
       CHECK (phase IN ('open', 'attack', 'in_progress', 'recovering', 'finished', 'aborted'));
   ```

   A unit test of `referee::db` fails when a wire name of `common` appears in
   no migration, and the tests against PostgreSQL insert every value of every
   vocabulary.
4. Update the queries in `crates/referee/src/db/`, their tests in
   `crates/referee/tests/postgres.rs` and this document.
5. Run `cargo nextest run --workspace` with `DATABASE_URL` set (`just db-up`
   starts a server). Without it the PostgreSQL tests are skipped locally with
   a message; they always run in CI.
