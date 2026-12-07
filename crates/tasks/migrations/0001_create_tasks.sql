-- Tasks managed by the `tasks` service.
CREATE TABLE tasks (
    id          uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    title       text        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    description text        CHECK (char_length(description) <= 2000),
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- `GET /api/tasks` lists the most recent tasks first.
CREATE INDEX tasks_created_at_idx ON tasks (created_at DESC, id DESC);
