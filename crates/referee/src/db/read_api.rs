//! Read-only queries of the read API, across several tables.
//!
//! The other modules hold the queries of one table each. The read API reads
//! a round with its attack and its diagnoses, the calls of a tournament
//! through its rounds, the usage events of a period: its queries join
//! tables, so they are here. Like the others, each function is one
//! statement on any executor, so `read_api::snapshot` can run them all in
//! one snapshot of the database.
//!
//! # Secrecy
//!
//! [`rounds`] reads Red's attack, and the facts the scoring stored with the
//! end of a round, for finished rounds only: the answer sheet of a round
//! being played is never read for the read API.

use std::collections::HashMap;

use common::read_api::{UsageCall, UsageTotals};
use common::{Attack, GradedDiagnosis, LlmUsage, Round, RoundId, Score, Timestamp, TournamentId};
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::types::{Json, Uuid};
use sqlx::{PgExecutor, Row};

use super::{diagnoses, from_stored, parse_name, rounds, to_bigint, DbError};
use crate::read_api::rounds::{RoundRecord, ScoringFacts};
use crate::read_api::usage::{BucketTokens, CallGroup, SideCost};

/// A set of rounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundScope {
    /// One round.
    Round(RoundId),
    /// The rounds of a tournament.
    Tournament(TournamentId),
    /// The rounds opened in `[start, end)`.
    OpenedBetween(Timestamp, Timestamp),
}

/// A set of model calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallScope {
    /// The calls made for one round.
    Round(RoundId),
    /// The calls made for the rounds of a tournament.
    Tournament(TournamentId),
    /// The calls made for the rounds opened in `[start, end)`.
    RoundsOpenedBetween(Timestamp, Timestamp),
    /// The calls the referee received in `[start, end)`.
    ReceivedBetween(Timestamp, Timestamp),
}

/// The tournaments of `series`, oldest first: the matchups the results of
/// any of them show.
pub async fn series_tournaments(
    db: impl PgExecutor<'_>,
    series: &str,
) -> Result<Vec<TournamentId>, DbError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM tournaments WHERE config->>'series' = $1 ORDER BY created_at, id",
    )
    .bind(series)
    .fetch_all(db)
    .await?;
    Ok(ids.into_iter().map(TournamentId).collect())
}

/// The most recently created tournament, among those created in
/// `[start, end)` when `created` is given; `None` when there is none.
pub async fn latest_tournament(
    db: impl PgExecutor<'_>,
    created: Option<(Timestamp, Timestamp)>,
) -> Result<Option<TournamentId>, DbError> {
    let id: Option<Uuid> = match created {
        None => {
            sqlx::query_scalar(
                "SELECT id FROM tournaments ORDER BY created_at DESC, id DESC LIMIT 1",
            )
            .fetch_optional(db)
            .await?
        }
        Some((start, end)) => {
            sqlx::query_scalar(
                "SELECT id FROM tournaments WHERE created_at >= $1 AND created_at < $2 \
                 ORDER BY created_at DESC, id DESC LIMIT 1",
            )
            .bind(start)
            .bind(end)
            .fetch_optional(db)
            .await?
        }
    };
    Ok(id.map(TournamentId))
}

/// How many tournaments were created in `[start, end)`.
pub async fn count_tournaments_created(
    db: impl PgExecutor<'_>,
    start: Timestamp,
    end: Timestamp,
) -> Result<u32, DbError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM tournaments WHERE created_at >= $1 AND created_at < $2",
    )
    .bind(start)
    .bind(end)
    .fetch_one(db)
    .await?;
    from_stored("count", count)
}

/// The rounds of `scope` in the order they were opened. A finished round
/// comes with Red's attack, the instant it was applied, the facts the
/// scoring stored with its end (migration `0003`) and whether it was
/// stopped (migration `0005`); a round being played with none of them. The
/// diagnoses ([`diagnoses`]) and the usage are left empty.
///
/// The attack was applied when the round entered `in_progress`: the instant
/// of its `red.attack` or `round.phase` event, the first of the two, which
/// carry the referee's clock like the other instants of the round; without
/// either event, when the attack was stored. The detection time runs from
/// there to `rounds.detected_at`.
pub async fn rounds(
    db: impl PgExecutor<'_>,
    scope: RoundScope,
) -> Result<Vec<RoundRecord>, DbError> {
    /// The query, with the condition that selects the rounds. SQL must be a
    /// literal for `sqlx`.
    macro_rules! select {
        ($where:literal) => {
            concat!(
                "SELECT r.id, r.tournament_id, r.number, r.phase, r.red_score, r.blue_score, \
                        r.winner, r.opened_at, r.finished_at, r.stopped, \
                        r.red_player, r.blue_player, \
                        a.kind, a.target, a.intensity, a.justification, \
                        CASE WHEN a.round_id IS NOT NULL THEN COALESCE( \
                            (SELECT min(e.at) FROM events e \
                             WHERE e.round_id = r.id \
                               AND (e.type = 'red.attack' \
                                    OR (e.type = 'round.phase' \
                                        AND e.data->>'phase' = 'in_progress'))), \
                            a.created_at) END AS attacked_at, \
                        CASE WHEN r.phase = 'finished' THEN r.detected_at END AS detected_at, \
                        CASE WHEN r.phase = 'finished' THEN r.attack_effective END \
                            AS attack_effective, \
                        CASE WHEN r.phase = 'finished' THEN \
                            (SELECT count(*) FROM tool_calls t \
                             WHERE t.round_id = r.id AND t.useless) \
                        ELSE 0 END AS useless_actions \
                 FROM rounds r \
                 LEFT JOIN attacks a ON a.round_id = r.id AND r.phase = 'finished' \
                 WHERE ",
                $where,
                " ORDER BY r.opened_at, r.number, r.id"
            )
        };
    }

    let query = match scope {
        RoundScope::Round(id) => sqlx::query(select!("r.id = $1")).bind(id.0),
        RoundScope::Tournament(id) => sqlx::query(select!("r.tournament_id = $1")).bind(id.0),
        RoundScope::OpenedBetween(start, end) => {
            sqlx::query(select!("r.opened_at >= $1 AND r.opened_at < $2"))
                .bind(start)
                .bind(end)
        }
    };
    let rows = query.fetch_all(db).await?;
    rows.iter().map(record_from_row).collect()
}

/// Blue's graded diagnoses in the rounds of `scope`, by round, first
/// attempt first.
pub async fn diagnoses(
    db: impl PgExecutor<'_>,
    scope: RoundScope,
) -> Result<HashMap<RoundId, Vec<GradedDiagnosis>>, DbError> {
    macro_rules! select {
        ($where:literal) => {
            concat!(
                "SELECT d.round_id, d.service, d.kind, d.outcome, d.attempt, d.attempts_left \
                 FROM diagnoses d JOIN rounds r ON r.id = d.round_id \
                 WHERE ",
                $where,
                " ORDER BY d.round_id, d.attempt"
            )
        };
    }

    let query = match scope {
        RoundScope::Round(id) => sqlx::query(select!("r.id = $1")).bind(id.0),
        RoundScope::Tournament(id) => sqlx::query(select!("r.tournament_id = $1")).bind(id.0),
        RoundScope::OpenedBetween(start, end) => {
            sqlx::query(select!("r.opened_at >= $1 AND r.opened_at < $2"))
                .bind(start)
                .bind(end)
        }
    };
    let rows = query.fetch_all(db).await?;

    let mut by_round: HashMap<RoundId, Vec<GradedDiagnosis>> = HashMap::new();
    for row in &rows {
        let round = RoundId(row.try_get::<Uuid, _>("round_id")?);
        by_round
            .entry(round)
            .or_default()
            .push(diagnoses::from_row(row)?);
    }
    Ok(by_round)
}

/// The calls of `scope`, added up by round, side and model, in a stable
/// order. A sum beyond the largest `bigint` is capped at it, as the sums of
/// `llm_calls` always are.
pub async fn call_groups(
    db: impl PgExecutor<'_>,
    scope: CallScope,
) -> Result<Vec<CallGroup>, DbError> {
    macro_rules! select {
        ($where:literal) => {
            concat!(
                "SELECT c.round_id, r.tournament_id, c.side, c.model, \
                        count(*) AS calls, \
                        LEAST(sum(c.input_tokens), 9223372036854775807)::bigint \
                            AS input_tokens, \
                        LEAST(sum(c.output_tokens), 9223372036854775807)::bigint \
                            AS output_tokens, \
                        LEAST(sum(c.cache_creation_input_tokens), 9223372036854775807)::bigint \
                            AS cache_creation_input_tokens, \
                        LEAST(sum(c.cache_read_input_tokens), 9223372036854775807)::bigint \
                            AS cache_read_input_tokens, \
                        LEAST(sum(c.duration_ms), 9223372036854775807)::bigint AS duration_ms, \
                        LEAST(sum(c.cost_micro_usd), 9223372036854775807)::bigint \
                            AS cost_micro_usd \
                 FROM llm_calls c JOIN rounds r ON r.id = c.round_id \
                 WHERE ",
                $where,
                " GROUP BY c.round_id, r.tournament_id, c.side, c.model \
                  ORDER BY c.round_id, c.side, c.model"
            )
        };
    }

    let query = match scope {
        CallScope::Round(id) => sqlx::query(select!("c.round_id = $1")).bind(id.0),
        CallScope::Tournament(id) => sqlx::query(select!("r.tournament_id = $1")).bind(id.0),
        CallScope::RoundsOpenedBetween(start, end) => {
            sqlx::query(select!("r.opened_at >= $1 AND r.opened_at < $2"))
                .bind(start)
                .bind(end)
        }
        CallScope::ReceivedBetween(start, end) => {
            sqlx::query(select!("c.created_at >= $1 AND c.created_at < $2"))
                .bind(start)
                .bind(end)
        }
    };
    let rows = query.fetch_all(db).await?;
    rows.iter().map(call_group_from_row).collect()
}

/// The cost of the calls the referee received from `since` on, added up by
/// round and side, each with whether its round is finished, in a stable
/// order. A sum beyond the largest `bigint` is capped at it.
pub async fn costs_since(
    db: impl PgExecutor<'_>,
    since: Timestamp,
) -> Result<Vec<SideCost>, DbError> {
    let rows = sqlx::query(
        "SELECT c.round_id, r.tournament_id, r.number, c.side, \
                r.phase = 'finished' AS finished, \
                LEAST(sum(c.cost_micro_usd), 9223372036854775807)::bigint AS cost_micro_usd \
         FROM llm_calls c JOIN rounds r ON r.id = c.round_id \
         WHERE c.created_at >= $1 \
         GROUP BY c.round_id, r.tournament_id, r.number, c.side, r.phase \
         ORDER BY c.round_id, c.side",
    )
    .bind(since)
    .fetch_all(db)
    .await?;

    rows.iter()
        .map(|row| {
            Ok(SideCost {
                round: RoundId(row.try_get::<Uuid, _>("round_id")?),
                tournament: TournamentId(row.try_get::<Uuid, _>("tournament_id")?),
                number: from_stored("rounds.number", row.try_get::<i64, _>("number")?)?,
                side: parse_name("llm_calls.side", row.try_get("side")?)?,
                finished: row.try_get("finished")?,
                cost_micro_usd: from_stored(
                    "cost_micro_usd",
                    row.try_get::<i64, _>("cost_micro_usd")?,
                )?,
            })
        })
        .collect()
}

/// The tokens of the calls of `scope`, by side and by bucket: the bucket of
/// a call is the number of whole `bucket_ms` between `origin` and the
/// instant the referee received it (negative before `origin`).
///
/// Only the scopes of a round and of a period of time are accepted; the
/// others are answered with no bucket.
pub async fn tokens_by_bucket(
    db: impl PgExecutor<'_>,
    scope: CallScope,
    origin: Timestamp,
    bucket_ms: u64,
) -> Result<Vec<BucketTokens>, DbError> {
    macro_rules! select {
        ($where:literal) => {
            concat!(
                "SELECT floor(extract(epoch FROM c.created_at - $1) * 1000 / $2)::bigint \
                            AS bucket, \
                        c.side, \
                        LEAST(sum(c.input_tokens::numeric + c.output_tokens \
                                  + c.cache_creation_input_tokens \
                                  + c.cache_read_input_tokens), \
                              9223372036854775807)::bigint AS tokens \
                 FROM llm_calls c \
                 WHERE ",
                $where,
                " GROUP BY 1, 2 ORDER BY 1, 2"
            )
        };
    }

    let bucket_ms = to_bigint("bucket_ms", bucket_ms.max(1))?;
    let query = match scope {
        CallScope::Round(id) => sqlx::query(select!("c.round_id = $3"))
            .bind(origin)
            .bind(bucket_ms)
            .bind(id.0),
        CallScope::ReceivedBetween(start, end) => {
            sqlx::query(select!("c.created_at >= $3 AND c.created_at < $4"))
                .bind(origin)
                .bind(bucket_ms)
                .bind(start)
                .bind(end)
        }
        CallScope::Tournament(_) | CallScope::RoundsOpenedBetween(..) => return Ok(Vec::new()),
    };
    let rows = query.fetch_all(db).await?;

    rows.iter()
        .map(|row| {
            Ok(BucketTokens {
                bucket: row.try_get("bucket")?,
                side: parse_name("llm_calls.side", row.try_get("side")?)?,
                tokens: from_stored("tokens", row.try_get::<i64, _>("tokens")?)?,
            })
        })
        .collect()
}

/// The newest `llm.usage` events of the calls of `scope`, newest first, at
/// most `limit`. A call of a period of time is one whose event is dated in
/// it; the scope of rounds opened in a period is answered with no call.
pub async fn recent_calls(
    db: impl PgExecutor<'_>,
    scope: CallScope,
    limit: u32,
) -> Result<Vec<UsageCall>, DbError> {
    macro_rules! select {
        ($where:literal) => {
            concat!(
                "SELECT seq, at, data FROM events \
                 WHERE type = 'llm.usage' AND ",
                $where,
                " ORDER BY seq DESC LIMIT $1"
            )
        };
    }

    let limit = i64::from(limit);
    let query = match scope {
        CallScope::Round(id) => sqlx::query(select!("round_id = $2")).bind(limit).bind(id.0),
        CallScope::Tournament(id) => sqlx::query(select!(
            "round_id IN (SELECT id FROM rounds WHERE tournament_id = $2)"
        ))
        .bind(limit)
        .bind(id.0),
        CallScope::ReceivedBetween(start, end) => sqlx::query(select!("at >= $2 AND at < $3"))
            .bind(limit)
            .bind(start)
            .bind(end),
        CallScope::RoundsOpenedBetween(..) => return Ok(Vec::new()),
    };
    let rows = query.fetch_all(db).await?;

    rows.iter()
        .map(|row| {
            let Json(data): Json<Value> = row.try_get("data")?;
            let usage: LlmUsage =
                serde_json::from_value(data).map_err(|error| DbError::InvalidStoredValue {
                    column: "events.data",
                    reason: format!("not a `llm.usage` event: {error}"),
                })?;
            Ok(UsageCall {
                seq: from_stored("events.seq", row.try_get::<i64, _>("seq")?)?,
                at: row.try_get("at")?,
                usage,
            })
        })
        .collect()
}

fn record_from_row(row: &PgRow) -> Result<RoundRecord, DbError> {
    let winner: Option<String> = row.try_get("winner")?;
    let round = Round {
        id: RoundId(row.try_get::<Uuid, _>("id")?),
        tournament_id: TournamentId(row.try_get::<Uuid, _>("tournament_id")?),
        number: from_stored("rounds.number", row.try_get::<i64, _>("number")?)?,
        phase: parse_name("rounds.phase", row.try_get("phase")?)?,
        score: Score {
            red: row.try_get("red_score")?,
            blue: row.try_get("blue_score")?,
        },
        winner: winner
            .map(|winner| parse_name("rounds.winner", &winner))
            .transpose()?,
        opened_at: row.try_get::<Timestamp, _>("opened_at")?,
        finished_at: row.try_get::<Option<Timestamp>, _>("finished_at")?,
    };

    let kind: Option<String> = row.try_get("kind")?;
    let attack = kind
        .map(|kind| -> Result<Attack, DbError> {
            let target: String = row.try_get("target")?;
            let intensity: Option<i64> = row.try_get("intensity")?;
            Ok(Attack {
                kind: parse_name("attacks.kind", &kind)?,
                target: parse_name("attacks.target", &target)?,
                intensity: intensity
                    .map(|intensity| from_stored("attacks.intensity", intensity))
                    .transpose()?,
                justification: row.try_get("justification")?,
                second: None,
            })
        })
        .transpose()?;

    let attacked_at: Option<Timestamp> = row.try_get("attacked_at")?;
    let detected_at: Option<Timestamp> = row.try_get("detected_at")?;
    let detection_ms = attacked_at
        .zip(detected_at)
        .and_then(|(attacked, detected)| {
            u64::try_from((detected - attacked).num_milliseconds()).ok()
        });

    Ok(RoundRecord {
        attack,
        players: rounds::players_from_row(row)?,
        stopped: row.try_get("stopped")?,
        attacked_at,
        scoring: ScoringFacts {
            detection_ms,
            attack_effective: row.try_get("attack_effective")?,
            useless_actions: from_stored(
                "useless_actions",
                row.try_get::<i64, _>("useless_actions")?,
            )?,
        },
        ..RoundRecord::new(round)
    })
}

fn call_group_from_row(row: &PgRow) -> Result<CallGroup, DbError> {
    let unsigned = |column: &'static str| -> Result<u64, DbError> {
        from_stored(column, row.try_get::<i64, _>(column)?)
    };
    let input_tokens = unsigned("input_tokens")?;
    let output_tokens = unsigned("output_tokens")?;
    let cache_creation_input_tokens = unsigned("cache_creation_input_tokens")?;
    let cache_read_input_tokens = unsigned("cache_read_input_tokens")?;

    Ok(CallGroup {
        round: RoundId(row.try_get::<Uuid, _>("round_id")?),
        tournament: TournamentId(row.try_get::<Uuid, _>("tournament_id")?),
        side: parse_name("llm_calls.side", row.try_get("side")?)?,
        model: row.try_get("model")?,
        totals: UsageTotals {
            calls: unsigned("calls")?,
            input_tokens,
            output_tokens,
            cache_creation_input_tokens,
            cache_read_input_tokens,
            total_tokens: input_tokens
                .saturating_add(output_tokens)
                .saturating_add(cache_creation_input_tokens)
                .saturating_add(cache_read_input_tokens),
            duration_ms: unsigned("duration_ms")?,
            cost_micro_usd: unsigned("cost_micro_usd")?,
        },
    })
}
