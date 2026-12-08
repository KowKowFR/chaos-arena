-- What the scoring engine (M3-11) decides about a tournament and its rounds,
-- kept for the results, the replay and a restart of the referee. Documented
-- in `docs/referee-database.md` and `docs/scoring.md`; update both with
-- every migration.

-- The rules a tournament is scored with (`scoring::ScoringRules`): the
-- scoring table and the SLO thresholds, as JSON. Written when the tournament
-- is created; the tournament is scored with them to its end, a restart of
-- the referee included, and its rounds can be scored again identically. NULL
-- for a tournament recorded without (before this migration, or without
-- scoring).
ALTER TABLE tournaments ADD COLUMN scoring jsonb;
ALTER TABLE tournaments
    ADD CONSTRAINT tournaments_scoring_check
        CHECK (scoring IS NULL OR jsonb_typeof(scoring) = 'object');

-- When the scoring counts the fault of the round as detected (the first
-- time Blue named the attacked service), and whether the attack was
-- effective (it breached the SLOs long enough). Written with the end of the
-- round, in the transaction that finishes it: NULL before, after a round
-- without a detection, and `attack_effective` NULL after a round without an
-- attack.
ALTER TABLE rounds ADD COLUMN detected_at timestamptz;
ALTER TABLE rounds ADD COLUMN attack_effective boolean;
ALTER TABLE rounds
    ADD CONSTRAINT rounds_detected_at_check
        CHECK (detected_at IS NULL OR (phase = 'finished' AND detected_at >= opened_at)),
    ADD CONSTRAINT rounds_attack_effective_check
        CHECK (attack_effective IS NULL OR phase = 'finished');

-- Whether the scoring counted the call as a useless action: an allowed
-- action of Blue that does not repair the fault of the round. Written with
-- the end of the round.
ALTER TABLE tool_calls ADD COLUMN useless boolean NOT NULL DEFAULT false;
ALTER TABLE tool_calls
    ADD CONSTRAINT tool_calls_useless_check
        CHECK (NOT useless OR (verdict = 'allowed' AND kind = 'action'));
