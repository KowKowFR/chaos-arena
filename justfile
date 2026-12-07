# Developer commands. Run `just` to list them.
#
# Prerequisites: Rust stable, cargo-nextest, Node.js with `npm ci` run in `web/`,
# and Docker with the Compose plugin.

# Values from an optional `.env` override the defaults below (see `.env.example`).
set dotenv-load

compose := "docker compose --file docker-compose.dev.yml"
database_url := env("DATABASE_URL", "postgres://arena:arena@127.0.0.1:5432/arena")

# List the available recipes.
default:
    @{{ just_executable() }} --list

# Start PostgreSQL, then run the referee against it.
dev: db-up
    DATABASE_URL={{ quote(database_url) }} cargo run --package referee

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

# Start PostgreSQL and wait until it accepts connections.
db-up:
    {{ compose }} up --detach --wait postgres

# Stop PostgreSQL and keep its data.
db-down:
    {{ compose }} down

# Delete the local database and start again from an empty one.
db-reset:
    {{ compose }} down --volumes
    {{ compose }} up --detach --wait postgres
