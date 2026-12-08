//! `GET /agents/rounds/current`: the round as the calling side may see it,
//! held until it moves when the agent asks.

use std::time::Duration;

use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use common::agent_api::{CurrentRound, Cursor, AFTER_PARAM, WAIT_MS_PARAM};

use super::{AgentError, Caller};
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/rounds/current", get(current))
}

/// Without `after`, or with a cursor other than the current one, the answer
/// comes at once; with the current cursor it is held for `wait_ms` at most
/// (capped by the referee) until the round or its phase changes.
async fn current(
    State(state): State<AppState>,
    Caller(side): Caller,
    RawQuery(query): RawQuery,
) -> Result<Json<CurrentRound>, AgentError> {
    let (after, wait) = parameters(query.as_deref().unwrap_or_default())?;
    let current = state.engine.current_round(side, after.as_ref(), wait).await;
    Ok(Json(current))
}

/// `after` and `wait_ms`; other parameters are ignored.
fn parameters(query: &str) -> Result<(Option<Cursor>, Duration), AgentError> {
    let mut after = None;
    let mut wait = Duration::ZERO;
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match name.as_ref() {
            AFTER_PARAM => after = Some(Cursor(value.into_owned())),
            WAIT_MS_PARAM => {
                let millis = value.parse::<u64>().map_err(|_| {
                    AgentError::invalid("`wait_ms` must be a number of milliseconds")
                })?;
                wait = Duration::from_millis(millis);
            }
            _ => {}
        }
    }
    Ok((after, wait))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use common::agent_api::{Cursor, ErrorCode};

    use super::parameters;

    #[test]
    fn the_cursor_and_the_wait_are_read_and_the_rest_ignored() {
        assert_eq!(parameters("").unwrap(), (None, Duration::ZERO));
        assert_eq!(
            parameters("after=abc%3Ain_progress&wait_ms=25000&x=1").unwrap(),
            (
                Some(Cursor("abc:in_progress".to_owned())),
                Duration::from_secs(25)
            )
        );
    }

    #[test]
    fn a_wait_that_is_not_a_number_is_an_invalid_request() {
        for query in ["wait_ms=soon", "wait_ms=-1", "wait_ms="] {
            let error = parameters(query).unwrap_err();
            assert_eq!(error.code(), &ErrorCode::InvalidRequest, "{query}");
        }
    }
}
