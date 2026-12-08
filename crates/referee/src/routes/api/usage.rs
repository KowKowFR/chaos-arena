//! `GET /api/usage`: the tokens and credits of a round, a tournament or the
//! current month.
//!
//! The query string is a `UsageQuery`, read strictly: `period` is required
//! and must be `round`, `tournament` or `month`; `round_id` only goes with
//! `period=round` and `tournament_id` with `period=tournament`; a parameter
//! given twice, an id that is not a UUID and a parameter the contract does
//! not define are refused. Every refusal is an `invalid_request` that says
//! what to change. An id that names nothing is a `round_not_found` or a
//! `tournament_not_found`. The report itself is
//! [`read_api::usage`](crate::read_api::usage).

use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use common::read_api::{
    ErrorBody, ErrorCode, UsagePeriod, UsageQuery, UsageReport, PERIOD_PARAM, ROUND_ID_PARAM,
    TOURNAMENT_ID_PARAM,
};

use super::error::ReadApiError;
use crate::engine::Clock;
use crate::read_api::usage::{self, UsageError};
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/usage", get(report))
}

/// A usage report.
///
/// Everything the Usage screen shows for one period, and what the usage
/// card of the Live screen needs: the totals of the period by side, the
/// grand totals of the round, the tournament and the month, the token chart,
/// the usage by model, Blue's efficiency, the monthly credits, the latest
/// calls and the rounds of the period. `last_seq` says which events of the
/// live stream the report already counts.
#[utoipa::path(
    get,
    path = "/api/usage",
    operation_id = "get_usage",
    tag = "usage",
    params(UsageQuery),
    responses(
        (status = 200, description = "The report. Served with zeros and empty lists when nothing has been played yet.", body = UsageReport),
        (
            status = 400,
            description = "`invalid_request`: `period` is missing or unknown, an id is not a \
                           UUID or goes with another period, a parameter is given twice or is \
                           not one of the three.",
            body = ErrorBody,
        ),
        (
            status = 404,
            description = "`round_not_found`, `tournament_not_found`: the id of the query names \
                           nothing.",
            body = ErrorBody,
        ),
        (status = 500, description = "`internal`: the referee failed.", body = ErrorBody),
    ),
)]
pub(super) async fn report(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> Result<Json<UsageReport>, ReadApiError> {
    let query = parse(raw.as_deref())
        .map_err(|message| ReadApiError::new(ErrorCode::InvalidRequest, message))?;

    match usage::report(&state.db, query, Clock::system().now()).await {
        Ok(report) => Ok(Json(report)),
        Err(error @ UsageError::RoundNotFound(_)) => Err(ReadApiError::new(
            ErrorCode::RoundNotFound,
            error.to_string(),
        )),
        Err(error @ UsageError::TournamentNotFound(_)) => Err(ReadApiError::new(
            ErrorCode::TournamentNotFound,
            error.to_string(),
        )),
        Err(UsageError::Db(error)) => Err(ReadApiError::internal(Box::new(error))),
    }
}

/// The longest part of a parameter name repeated in an error message.
const MAX_ECHOED_CHARS: usize = 40;

/// Reads the query string of `GET /api/usage`, without its `?`.
///
/// # Errors
///
/// What is wrong with it, for the message of an `invalid_request`.
fn parse(raw: Option<&str>) -> Result<UsageQuery, String> {
    let mut period: Option<UsagePeriod> = None;
    let mut round_id = None;
    let mut tournament_id = None;

    for (name, value) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        let duplicate = match name.as_ref() {
            PERIOD_PARAM => period
                .replace(value.parse().map_err(|_| {
                    format!("`{PERIOD_PARAM}` must be `round`, `tournament` or `month`")
                })?)
                .is_some(),
            ROUND_ID_PARAM => round_id
                .replace(
                    value
                        .parse()
                        .map_err(|_| format!("`{ROUND_ID_PARAM}` must be a round id, a UUID"))?,
                )
                .is_some(),
            TOURNAMENT_ID_PARAM => tournament_id
                .replace(value.parse().map_err(|_| {
                    format!("`{TOURNAMENT_ID_PARAM}` must be a tournament id, a UUID")
                })?)
                .is_some(),
            other => {
                let other: String = other.chars().take(MAX_ECHOED_CHARS).collect();
                return Err(format!(
                    "unknown query parameter `{other}`: the parameters are `{PERIOD_PARAM}`, \
                     `{ROUND_ID_PARAM}` and `{TOURNAMENT_ID_PARAM}`"
                ));
            }
        };
        if duplicate {
            return Err(format!("`{name}` must be given once"));
        }
    }

    let period = period.ok_or_else(|| {
        format!(
            "the `{PERIOD_PARAM}` query parameter is required: `round`, `tournament` or `month`"
        )
    })?;
    if round_id.is_some() && period != UsagePeriod::Round {
        return Err(format!(
            "`{ROUND_ID_PARAM}` only goes with `{PERIOD_PARAM}=round`"
        ));
    }
    if tournament_id.is_some() && period != UsagePeriod::Tournament {
        return Err(format!(
            "`{TOURNAMENT_ID_PARAM}` only goes with `{PERIOD_PARAM}=tournament`"
        ));
    }
    Ok(UsageQuery {
        period,
        round_id,
        tournament_id,
    })
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use common::read_api::{UsagePeriod, UsageQuery};
    use common::{RoundId, TournamentId};
    use sqlx::types::Uuid;

    use super::parse;
    use crate::test_support::{request, state};

    const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
    const TOURNAMENT: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";

    fn round() -> RoundId {
        RoundId(Uuid::parse_str(ROUND).unwrap())
    }

    fn tournament() -> TournamentId {
        TournamentId(Uuid::parse_str(TOURNAMENT).unwrap())
    }

    #[test]
    fn the_three_periods_are_read_with_or_without_their_id() {
        assert_eq!(
            parse(Some("period=round")),
            Ok(UsageQuery::latest(UsagePeriod::Round))
        );
        assert_eq!(
            parse(Some("period=tournament")),
            Ok(UsageQuery::latest(UsagePeriod::Tournament))
        );
        assert_eq!(
            parse(Some("period=month")),
            Ok(UsageQuery::latest(UsagePeriod::Month))
        );
        assert_eq!(
            parse(Some(&format!("period=round&round_id={ROUND}"))),
            Ok(UsageQuery::round(round()))
        );
        assert_eq!(
            parse(Some(&format!(
                "tournament_id={TOURNAMENT}&period=tournament"
            ))),
            Ok(UsageQuery::tournament(tournament()))
        );
    }

    #[test]
    fn the_query_strings_of_the_clients_are_read_back() {
        for query in [
            UsageQuery::latest(UsagePeriod::Month),
            UsageQuery::round(round()),
            UsageQuery::tournament(tournament()),
        ] {
            assert_eq!(parse(Some(&query.to_query_string())), Ok(query));
        }
        // Percent-encoded, as a browser may send it.
        assert_eq!(
            parse(Some("period=%72ound")),
            Ok(UsageQuery::latest(UsagePeriod::Round))
        );
    }

    #[test]
    fn the_period_is_required_and_must_be_known() {
        for raw in [None, Some(""), Some("&")] {
            let error = parse(raw).unwrap_err();
            assert!(error.contains("`period`"), "{raw:?}: {error}");
        }
        assert_eq!(
            parse(Some("period=year")),
            Err("`period` must be `round`, `tournament` or `month`".to_owned())
        );
        assert!(parse(Some("period=Round")).is_err());
        assert!(parse(Some("period=")).is_err());
    }

    #[test]
    fn an_id_must_be_a_uuid_and_go_with_its_period() {
        assert_eq!(
            parse(Some("period=round&round_id=7")),
            Err("`round_id` must be a round id, a UUID".to_owned())
        );
        assert_eq!(
            parse(Some("period=tournament&tournament_id=")),
            Err("`tournament_id` must be a tournament id, a UUID".to_owned())
        );
        assert_eq!(
            parse(Some(&format!("period=month&round_id={ROUND}"))),
            Err("`round_id` only goes with `period=round`".to_owned())
        );
        assert_eq!(
            parse(Some(&format!("period=round&tournament_id={TOURNAMENT}"))),
            Err("`tournament_id` only goes with `period=tournament`".to_owned())
        );
    }

    #[test]
    fn unknown_and_repeated_parameters_are_refused() {
        assert_eq!(
            parse(Some(&format!("period=round&roundid={ROUND}"))),
            Err(
                "unknown query parameter `roundid`: the parameters are `period`, `round_id` and \
                 `tournament_id`"
                    .to_owned()
            )
        );
        assert_eq!(
            parse(Some("period=round&period=month")),
            Err("`period` must be given once".to_owned())
        );
        let long = format!("period=month&{}=1", "x".repeat(500));
        assert!(parse(Some(&long)).unwrap_err().len() < 200);
    }

    #[tokio::test]
    async fn a_query_that_cannot_be_read_is_an_invalid_request() {
        for path in [
            "/api/usage",
            "/api/usage?period=year",
            "/api/usage?period=month&round_id=0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
        ] {
            let (status, body) = request(crate::app(state()), Method::GET, path).await;

            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(body["error"]["code"], "invalid_request", "{path}");
        }
    }
}
