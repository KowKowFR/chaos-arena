# Developer commands. Run `just` to list them.
#
# Prerequisites: Rust stable, cargo-nextest, Node.js with `npm ci` run in `web/`,
# and Docker with the Compose plugin.

# Values from an optional `.env` override the defaults below (see `.env.example`).
set dotenv-load

compose := "docker compose --file docker-compose.dev.yml"
# The referee has a database of its own, `referee`, next to the `arena` database
# of the `tasks` service: each service keeps its own migration history.
referee_database_url := env("REFEREE_DATABASE_URL", "postgres://arena:arena@127.0.0.1:5432/referee")

# List the available recipes.
default:
    @{{ just_executable() }} --list

# Start PostgreSQL, then run the referee against its own database.
dev: db-up
    DATABASE_URL={{ quote(referee_database_url) }} cargo run --package referee

# Run the agent of one side, `red` or `blue`, against the referee of `just dev`.
agent side:
    AGENT_SIDE={{ quote(side) }} REFEREE_URL="${REFEREE_URL:-http://127.0.0.1:8081}" LOG_FORMAT="${LOG_FORMAT:-text}" cargo run --package agents

# Run the web dev server.
web-dev:
    cd web && npm run dev

# Run the Rust and web test suites.
test: test-rust test-web

# Run the Rust tests.
test-rust:
    cargo nextest run --workspace

# Run the web tests.
test-web:
    cd web && npm test

# Check formatting and lint the Rust workspace and the web app.
lint: lint-rust lint-web

# Check Rust formatting and run Clippy with warnings denied.
lint-rust:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings

# Lint the web app.
lint-web:
    cd web && npm run lint

# Format the Rust workspace in place.
fmt:
    cargo fmt --all

# Build the web app for production.
web-build:
    cd web && npm run build

# Run every check required before pushing.
check: lint test web-build

# Start PostgreSQL, wait until it accepts connections and create the `referee` database if it is missing.
db-up:
    {{ compose }} up --detach --wait postgres
    {{ compose }} exec --no-TTY postgres sh -c 'psql --username "$POSTGRES_USER" --dbname referee --command "SELECT 1" >/dev/null 2>&1 || createdb --username "$POSTGRES_USER" referee'

# Stop PostgreSQL and keep its data.
db-down:
    {{ compose }} down

# Delete the local databases and start again from empty ones.
db-reset:
    {{ compose }} down --volumes
    @{{ just_executable() }} db-up
