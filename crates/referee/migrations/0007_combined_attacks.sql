-- An attack may combine two faults (issue #208). Documented in
-- `docs/referee-database.md`; update that document with every migration.

-- The second fault of a combined attack (`common::Attack::second`): NULL in
-- all three columns for an attack of one fault, which every attack stored
-- before this migration is. The first fault stays in `kind`, `target` and
-- `intensity`.
ALTER TABLE attacks ADD COLUMN second_kind text;
ALTER TABLE attacks ADD COLUMN second_target text;
ALTER TABLE attacks ADD COLUMN second_intensity bigint;
ALTER TABLE attacks
    ADD CONSTRAINT attacks_second_kind_check
        CHECK (second_kind IN ('pod_kill', 'network_latency', 'packet_loss', 'http_error',
                               'cpu_stress', 'memory_stress', 'bad_config', 'scale_to_zero')),
    ADD CONSTRAINT attacks_second_target_check
        CHECK (second_target IN ('gateway', 'tasks', 'notifier')),
    ADD CONSTRAINT attacks_second_intensity_check
        CHECK (second_intensity BETWEEN 0 AND 4294967295),
    -- The kind and the target of the second fault are set together, its
    -- intensity only with them, and never the same kind twice.
    ADD CONSTRAINT attacks_second_check
        CHECK ((second_kind IS NULL) = (second_target IS NULL)
           AND (second_intensity IS NULL OR second_kind IS NOT NULL)
           AND (second_kind IS NULL OR second_kind <> kind));

-- A round now has at most two faults that may still be in the cluster: the
-- first fault of its attack and, for a combined attack, the second one, whose
-- record carries `"second": true`. Each may be pending once.
DROP INDEX injections_round_pending_key;
CREATE UNIQUE INDEX injections_round_pending_key
    ON injections (round_id, (COALESCE((injection ->> 'second')::boolean, false)))
    WHERE removed_at IS NULL;
