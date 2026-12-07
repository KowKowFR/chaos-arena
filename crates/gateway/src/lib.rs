//! Target app: public entry point that proxies requests to the tasks service.

mod config;

pub use config::{
    Config, ConfigError, DEFAULT_LISTEN_ADDR, DEFAULT_UPSTREAM_TIMEOUT, LISTEN_ADDR_VAR,
    TASKS_URL_VAR, UPSTREAM_TIMEOUT_VAR,
};
