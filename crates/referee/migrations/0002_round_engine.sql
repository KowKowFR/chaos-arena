-- What the round engine needs to survive a restart of the referee: when the
-- current phase of a round began, the faults it applied with what removing
-- them takes, and the answers it gave to the agents' keyed requests.
-- Documented in `docs/referee-database.md`; update that document with every
-- migration.

-- When the round entered its current phase. The timeout of the phase runs
-- from here, so a referee that restarts finds the deadline where it was. Set
-- with the phase, in the same statement. Rounds stored before this migration
-- get the best value they have: their end, or their opening.
ALTER TABLE rounds ADD COLUMN phase_since timestamptz;
UPDATE rounds SET phase_since = COALESCE(finished_at, opened_at);
ALTER TABLE rounds ALTER COLUMN phase_since SET NOT NULL;
ALTER TABLE rounds
    ADD CONSTRAINT rounds_phase_since_check CHECK (phase_since >= opened_at);

-- The faults the referee planned for a round (`faults::Injection`), stored
-- before they are applied: whatever happens next, a referee can find what it
-- may have left in the cluster and how to take it away. Like the attack, it
-- names the fault: never served to Blue.
CREATE TABLE injections (
    id         bigint      NOT NULL GENERATED ALWAYS AS IDENTITY,
    round_id   uuid        NOT NULL,
    -- The `Injection` as JSON: the round, the target, the fault and what
    -- removing it restores.
    injection  jsonb       NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    -- When the referee removed the fault, or made sure there was nothing
    -- left of it. NULL while it may still be in the cluster.
    removed_at timestamptz,
    CONSTRAINT injections_pkey PRIMARY KEY (id),
    CONSTRAINT injections_round_id_fkey
        FOREIGN KEY (round_id) REFERENCES rounds (id) ON DELETE CASCADE,
    CONSTRAINT injections_injection_check CHECK (jsonb_typeof(injection) = 'object')
);

-- A round has at most one fault that may still be in the cluster. An attack
-- whose fault could not be applied leaves a removed row, and the next attempt
-- of the round adds its own.
CREATE UNIQUE INDEX injections_round_pending_key
    ON injections (round_id) WHERE removed_at IS NULL;

-- The answer given to each `Idempotency-Key` of an agent: the same request
-- sent again gets it back, and nothing runs twice. Only answers that were
-- given are kept, so only successes. Written in the transaction of the record
-- the request produced (the attack, the tool call), never on its own when
-- there is one.
CREATE TABLE idempotency_keys (
    side       text        NOT NULL,
    key        uuid        NOT NULL,
    -- The round the request was about.
    round_id   uuid        NOT NULL,
    -- What identifies the request: its path and its body, as the referee read
    -- them. The same key with another request is refused.
    request    text        NOT NULL,
    -- The HTTP status and the JSON body of the answer; NULL for an answer
    -- without a body (204).
    status     smallint    NOT NULL,
    body       jsonb,
    created_at timestamptz NOT NULL DEFAULT now(),
    -- Keys are scoped by side.
    CONSTRAINT idempotency_keys_pkey PRIMARY KEY (side, key),
    CONSTRAINT idempotency_keys_round_id_fkey
        FOREIGN KEY (round_id) REFERENCES rounds (id) ON DELETE CASCADE,
    CONSTRAINT idempotency_keys_side_check CHECK (side IN ('red', 'blue')),
    CONSTRAINT idempotency_keys_status_check CHECK (status BETWEEN 200 AND 299)
);
