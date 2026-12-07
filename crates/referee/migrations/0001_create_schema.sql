-- Schema of the referee: tournaments, their rounds and everything recorded
-- during a round. Documented in `docs/referee-database.md`; update that
-- document with every migration.
--
-- Conventions:
-- - Closed vocabularies of the `common` crate (phase, side, fault kind, ...)
--   are `text` columns holding the wire name, limited by a CHECK constraint.
--   Adding a value is one `ALTER TABLE ... DROP CONSTRAINT ... ADD CONSTRAINT`.
-- - Every constraint and index is named, so a later migration can refer to it.
-- - Unsigned 32-bit integers are `bigint` with a range check; unsigned 64-bit
--   integers are `bigint` limited to non-negative values.
-- - Instants are `timestamptz` (microsecond precision).

-- A series of rounds played by one Red and one Blue configuration.
CREATE TABLE tournaments (
    id          uuid        NOT NULL,
    -- The tournament configuration, stored as submitted. Its shape belongs to
    -- the code that reads it, not to the schema.
    config      jsonb       NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    -- NULL while the tournament is running.
    ended_at    timestamptz,
    -- Why the tournament ended before its last round; NULL when it is still
    -- running or was played to the end.
    stop_reason text,
    CONSTRAINT tournaments_pkey PRIMARY KEY (id),
    CONSTRAINT tournaments_stop_reason_check
        CHECK (stop_reason IS NULL OR ended_at IS NOT NULL)
);

-- One round of a tournament (`common::Round`).
CREATE TABLE rounds (
    id            uuid        NOT NULL,
    tournament_id uuid        NOT NULL,
    -- Position in the tournament, starting at 1.
    number        bigint      NOT NULL,
    phase         text        NOT NULL,
    red_score     integer     NOT NULL,
    blue_score    integer     NOT NULL,
    winner        text,
    opened_at     timestamptz NOT NULL,
    finished_at   timestamptz,
    CONSTRAINT rounds_pkey PRIMARY KEY (id),
    CONSTRAINT rounds_tournament_id_fkey
        FOREIGN KEY (tournament_id) REFERENCES tournaments (id) ON DELETE CASCADE,
    -- Also the index behind "the rounds of a tournament, in order".
    CONSTRAINT rounds_tournament_number_key UNIQUE (tournament_id, number),
    CONSTRAINT rounds_number_check CHECK (number BETWEEN 1 AND 4294967295),
    CONSTRAINT rounds_phase_check
        CHECK (phase IN ('open', 'attack', 'in_progress', 'recovering', 'finished')),
    CONSTRAINT rounds_winner_check CHECK (winner IN ('red', 'blue')),
    -- A round has an end time exactly when it is finished, and a winner only
    -- once it is finished.
    CONSTRAINT rounds_finished_at_check
        CHECK ((phase = 'finished') = (finished_at IS NOT NULL)),
    CONSTRAINT rounds_winner_finished_check
        CHECK (winner IS NULL OR phase = 'finished')
);

-- Red's move for a round (`common::Attack`): the hidden answer sheet.
-- The primary key is the round: one attack per round.
CREATE TABLE attacks (
    round_id      uuid        NOT NULL,
    kind          text        NOT NULL,
    target        text        NOT NULL,
    intensity     bigint,
    justification text        NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT attacks_pkey PRIMARY KEY (round_id),
    CONSTRAINT attacks_round_id_fkey
        FOREIGN KEY (round_id) REFERENCES rounds (id) ON DELETE CASCADE,
    CONSTRAINT attacks_kind_check
        CHECK (kind IN ('pod_kill', 'network_latency', 'packet_loss', 'http_error',
                        'cpu_stress', 'memory_stress', 'bad_config', 'scale_to_zero')),
    CONSTRAINT attacks_target_check CHECK (target IN ('gateway', 'tasks', 'notifier')),
    CONSTRAINT attacks_intensity_check CHECK (intensity BETWEEN 0 AND 4294967295)
);

-- Every tool call the referee ruled on (`common::ToolCall`), refused ones
-- included, and what the allowed ones returned (`common::ToolResult`).
CREATE TABLE tool_calls (
    id              uuid        NOT NULL,
    round_id        uuid        NOT NULL,
    side            text        NOT NULL,
    -- The name the agent asked for. Not limited to the catalogue: a call to a
    -- tool that does not exist is recorded too, and refused.
    tool            text        NOT NULL,
    -- Category of the tool when the call was made; NULL for a name outside the
    -- catalogue.
    kind            text,
    args            jsonb       NOT NULL,
    verdict         text        NOT NULL,
    refusal_reason  text,
    refusal_message text,
    called_at       timestamptz NOT NULL DEFAULT now(),
    -- The result, set once when an allowed call returns.
    output          text,
    is_error        boolean,
    completed_at    timestamptz,
    CONSTRAINT tool_calls_pkey PRIMARY KEY (id),
    -- Target of the foreign key of `diagnoses`, which proves that a diagnosis
    -- and its `declare` call belong to the same round.
    CONSTRAINT tool_calls_id_round_key UNIQUE (id, round_id),
    CONSTRAINT tool_calls_round_id_fkey
        FOREIGN KEY (round_id) REFERENCES rounds (id) ON DELETE CASCADE,
    CONSTRAINT tool_calls_side_check CHECK (side IN ('red', 'blue')),
    CONSTRAINT tool_calls_kind_check
        CHECK (kind IN ('observation', 'action', 'diagnosis')),
    CONSTRAINT tool_calls_args_check CHECK (jsonb_typeof(args) = 'object'),
    CONSTRAINT tool_calls_verdict_check CHECK (verdict IN ('allowed', 'refused')),
    CONSTRAINT tool_calls_refusal_reason_check
        CHECK (refusal_reason IN ('tool_not_allowed', 'invalid_arguments', 'out_of_bounds',
                                  'call_budget_exhausted', 'action_limit_reached',
                                  'attempts_exhausted')),
    -- A refused call has a reason and a message; an allowed call has neither.
    CONSTRAINT tool_calls_refusal_check
        CHECK ((verdict = 'refused') = (refusal_reason IS NOT NULL)
           AND (verdict = 'refused') = (refusal_message IS NOT NULL)),
    -- The three result columns are set together, and only for an allowed call.
    CONSTRAINT tool_calls_result_check
        CHECK ((output IS NULL) = (is_error IS NULL)
           AND (output IS NULL) = (completed_at IS NULL)
           AND (output IS NULL OR verdict = 'allowed'))
);

-- The calls of one side in a round: tool budgets and the round log.
CREATE INDEX tool_calls_round_side_idx ON tool_calls (round_id, side);

-- Blue's graded diagnoses (`common::GradedDiagnosis`), one row per attempt.
-- The primary key numbers the attempts of a round: no attempt is recorded twice.
CREATE TABLE diagnoses (
    round_id      uuid        NOT NULL,
    attempt       smallint    NOT NULL,
    -- The `declare` call this attempt was submitted as.
    tool_call_id  uuid        NOT NULL,
    service       text        NOT NULL,
    kind          text        NOT NULL,
    outcome       text        NOT NULL,
    attempts_left smallint    NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT diagnoses_pkey PRIMARY KEY (round_id, attempt),
    CONSTRAINT diagnoses_tool_call_id_key UNIQUE (tool_call_id),
    CONSTRAINT diagnoses_round_id_fkey
        FOREIGN KEY (round_id) REFERENCES rounds (id) ON DELETE CASCADE,
    CONSTRAINT diagnoses_tool_call_fkey
        FOREIGN KEY (tool_call_id, round_id) REFERENCES tool_calls (id, round_id)
        ON DELETE CASCADE,
    -- Three attempts per round.
    CONSTRAINT diagnoses_attempt_check CHECK (attempt BETWEEN 1 AND 3),
    CONSTRAINT diagnoses_attempts_left_check
        CHECK (attempts_left BETWEEN 0 AND 3 - attempt),
    CONSTRAINT diagnoses_service_check CHECK (service IN ('gateway', 'tasks', 'notifier')),
    CONSTRAINT diagnoses_kind_check
        CHECK (kind IN ('pod_kill', 'network_latency', 'packet_loss', 'http_error',
                        'cpu_stress', 'memory_stress', 'bad_config', 'scale_to_zero')),
    CONSTRAINT diagnoses_outcome_check CHECK (outcome IN ('correct', 'partial', 'wrong'))
);

-- A correct diagnosis ends the investigation: at most one per round.
CREATE UNIQUE INDEX diagnoses_one_correct_per_round_key
    ON diagnoses (round_id) WHERE outcome = 'correct';

-- The usage of every model call reported by an agent (`common::LlmUsage`).
-- Totals are always computed from these rows, never stored.
CREATE TABLE llm_calls (
    id                          bigint      NOT NULL GENERATED ALWAYS AS IDENTITY,
    round_id                    uuid        NOT NULL,
    side                        text        NOT NULL,
    -- Identifier of the model that answered; any provider, any local model.
    model                       text        NOT NULL,
    input_tokens                bigint      NOT NULL,
    output_tokens               bigint      NOT NULL,
    cache_creation_input_tokens bigint      NOT NULL,
    cache_read_input_tokens     bigint      NOT NULL,
    duration_ms                 bigint      NOT NULL,
    -- Millionths of a US dollar.
    cost_micro_usd              bigint      NOT NULL,
    created_at                  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT llm_calls_pkey PRIMARY KEY (id),
    CONSTRAINT llm_calls_round_id_fkey
        FOREIGN KEY (round_id) REFERENCES rounds (id) ON DELETE CASCADE,
    CONSTRAINT llm_calls_side_check CHECK (side IN ('red', 'blue')),
    CONSTRAINT llm_calls_input_tokens_check CHECK (input_tokens >= 0),
    CONSTRAINT llm_calls_output_tokens_check CHECK (output_tokens >= 0),
    CONSTRAINT llm_calls_cache_creation_input_tokens_check
        CHECK (cache_creation_input_tokens >= 0),
    CONSTRAINT llm_calls_cache_read_input_tokens_check CHECK (cache_read_input_tokens >= 0),
    CONSTRAINT llm_calls_duration_ms_check CHECK (duration_ms >= 0),
    CONSTRAINT llm_calls_cost_micro_usd_check CHECK (cost_micro_usd >= 0)
);

-- Usage of a round, and of a tournament through its rounds.
CREATE INDEX llm_calls_round_side_idx ON llm_calls (round_id, side);
-- Usage of a period of time (the current month).
CREATE INDEX llm_calls_created_at_idx ON llm_calls (created_at);

-- The last `seq` given to an event. A single row: taking the next number
-- locks it until the transaction ends, so numbers are handed out in commit
-- order and a rolled back insert gives its number back.
CREATE TABLE event_seq (
    singleton boolean NOT NULL DEFAULT true,
    last_seq  bigint  NOT NULL DEFAULT 0,
    CONSTRAINT event_seq_pkey PRIMARY KEY (singleton),
    CONSTRAINT event_seq_singleton_check CHECK (singleton),
    CONSTRAINT event_seq_last_seq_check CHECK (last_seq >= 0)
);

INSERT INTO event_seq DEFAULT VALUES;

-- Every event of the live stream (`common::Event`), in stream order.
CREATE TABLE events (
    -- Position in the stream, assigned by the trigger below: strictly
    -- increasing in commit order, without gaps.
    seq      bigint      NOT NULL,
    at       timestamptz NOT NULL,
    round_id uuid        NOT NULL,
    -- The dotted event name and its payload, as on the wire.
    type     text        NOT NULL,
    data     jsonb       NOT NULL,
    CONSTRAINT events_pkey PRIMARY KEY (seq),
    CONSTRAINT events_round_id_fkey
        FOREIGN KEY (round_id) REFERENCES rounds (id) ON DELETE CASCADE,
    CONSTRAINT events_type_check
        CHECK (type IN ('round.opened', 'round.phase', 'round.finished', 'red.attack',
                        'agent.text', 'tool.call', 'tool.result', 'llm.usage',
                        'slo.sample', 'score.updated'))
);

-- The events of one round in stream order: the round log and the replay.
CREATE INDEX events_round_seq_idx ON events (round_id, seq);

-- Gives every new event the next `seq`, whatever the insert asked for.
-- The function keeps the search path of the migration, so it always finds the
-- `event_seq` created next to it.
CREATE FUNCTION events_assign_seq() RETURNS trigger
LANGUAGE plpgsql
SET search_path FROM CURRENT
AS $$
BEGIN
    UPDATE event_seq SET last_seq = last_seq + 1 RETURNING last_seq INTO STRICT NEW.seq;
    RETURN NEW;
END;
$$;

CREATE TRIGGER events_assign_seq
    BEFORE INSERT ON events
    FOR EACH ROW EXECUTE FUNCTION events_assign_seq();
