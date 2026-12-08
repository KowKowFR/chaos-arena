-- What makes a usage report count once (M3-14): the `Idempotency-Key` of
-- `POST /agents/usage`, which identifies the model call, is stored with the
-- usage it reported. Documented in `docs/referee-database.md`; update that
-- document with every migration.

-- The key the agent drew for the model call and sent with every attempt to
-- report it. The referee stores it in the transaction that stores the usage
-- and the answer to the key (`idempotency_keys`, status 204), so a retried
-- report is answered from there and never makes a second row.
--
-- No row was written by an agent before this migration: the endpoint did not
-- exist. Rows written by other means get a fresh key, which no agent holds.
ALTER TABLE llm_calls ADD COLUMN idempotency_key uuid;
UPDATE llm_calls SET idempotency_key = gen_random_uuid();
ALTER TABLE llm_calls ALTER COLUMN idempotency_key SET NOT NULL;

-- One row per model call. Keys are scoped by side, as in `idempotency_keys`:
-- the same key from the other side is another call.
ALTER TABLE llm_calls
    ADD CONSTRAINT llm_calls_side_idempotency_key_key UNIQUE (side, idempotency_key);
