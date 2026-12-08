-- The operator can stop a running tournament (`POST /api/tournaments/{id}/stop`).
-- Documented in `docs/referee-database.md`; update that document with every
-- migration.

-- Whether the round ended because the operator stopped its tournament while
-- it was played: the outcome `stopped` of the read API, which nothing else
-- that is stored tells apart from a timeout. Written in the transaction that
-- finishes the round and ends its tournament. A stopped round is finished
-- and has no winner. Rounds stored before this migration were not stopped.
ALTER TABLE rounds ADD COLUMN stopped boolean NOT NULL DEFAULT false;
ALTER TABLE rounds
    ADD CONSTRAINT rounds_stopped_check
        CHECK (NOT stopped OR (phase = 'finished' AND winner IS NULL));
