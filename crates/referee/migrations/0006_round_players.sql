-- A tournament can alternate roles: its two models swap sides every round.
-- Documented in `docs/referee-database.md`; update that document with every
-- migration.

-- Who played each side of the round, as the engine assigned them when it
-- opened the round: the JSON of `common::read_api::RedPlayer` and
-- `BluePlayer`. Written once, in the insert of the round. NULL for the rounds
-- stored before this migration, whose players are those of the tournament's
-- configuration, which could not alternate roles then.
ALTER TABLE rounds ADD COLUMN red_player jsonb;
ALTER TABLE rounds ADD COLUMN blue_player jsonb;
ALTER TABLE rounds
    ADD CONSTRAINT rounds_players_check
        CHECK ((red_player IS NULL) = (blue_player IS NULL));
