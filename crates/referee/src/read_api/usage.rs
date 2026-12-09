//! The report of `GET /api/usage`.
//!
//! [`report`] reads the record in one snapshot and [`UsageInputs::report`]
//! computes the [`UsageReport`] of the contract from it. `docs/read-api.md`
//! defines every field; what this module adds is where each number is read
//! from.
//!
//! # The period
//!
//! | `period` | Its calls | Its rounds | `tournament` |
//! | --- | --- | --- | --- |
//! | `round` | the calls of the round | the round | the tournament of the round |
//! | `tournament` | the calls of its rounds | its rounds | the tournament |
//! | `month` | the calls received in the current UTC month | the rounds opened in the month | the latest tournament created in the month |
//!
//! `round_id` and `tournament_id` left out mean the latest round opened and
//! the latest tournament created. With nothing played yet the report is
//! still served: zeros, empty lists, no tournament.
//!
//! # Where the numbers come from
//!
//! - **Calls**: the `llm_calls` table, one row per call, added up by the
//!   database. The totals, the models, the series, the usage of each round
//!   and the credits all add the same rows, so they agree with each other.
//! - **`recent_calls` and `last_seq`**: the `llm.usage` events of the live
//!   stream, which carry the `seq` a client compares with.
//! - **Credits**: the cost of the calls received in the month from a side
//!   that its tournament plays on the API credits
//!   ([`Connection::ApiCredits`]); the usage record does not say which
//!   connection it used, the configuration does.
//! - **Prepaid credits** ([`ApiCredits`], when the referee is told them):
//!   the same rule from the instant they start, whatever the month. The
//!   average cost of a round is taken over the finished rounds with calls
//!   among those, from the cost of those calls: a round played without the
//!   credits does not lower it.
//! - **Blue's efficiency**: the rounds of the period that are finished with
//!   an attack applied, each counted for the model its tournament gives
//!   Blue; one entry per model Blue plays in the tournament of the report or
//!   in a round of the period, those with calls in the order of `by_model`,
//!   then the others by id.
//!
//! # `last_seq`
//!
//! The report and `last_seq` are read in the same snapshot. The usage
//! endpoint stores a call, then publishes its `llm.usage` event, so a call
//! stored a moment before the report is read and published a moment after
//! is counted by the report and also arrives on the stream with a greater
//! `seq`: a client that follows the stream counts it twice until its next
//! report. The window is the time between the two writes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{Datelike, NaiveDate, TimeDelta};
use common::read_api::{
    tokens_per_resolved_round, Connection, CreditBalance, CreditBudget, ModelEfficiency,
    ModelUsage, Tournament, TournamentConfig, UsageBucket, UsageBySide, UsageCall, UsageOverview,
    UsagePeriod, UsagePoint, UsageQuery, UsageReport, UsageSeries, UsageTotals,
};
use common::{RoundId, Side, Timestamp, TournamentId};
use sqlx::PgPool;

use super::rounds::RoundRecord;
use super::ReadError;
use crate::db::read_api::{self as queries, CallScope, RoundScope};
use crate::db::{events, rounds, tournaments, DbError};

/// Prepaid API credits, as the referee is told them (`API_CREDITS_USD` and
/// `API_CREDITS_SINCE`, see [`crate::config`]): an amount that does not
/// reset, and the instant from which the calls count against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiCredits {
    /// The credits bought, in millionths of a US dollar. Never zero.
    pub amount_micro_usd: u64,
    /// The instant from which the calls count against them.
    pub since: Timestamp,
}

/// The cost of the calls one side made for one round, among those the
/// referee received since the prepaid credits start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SideCost {
    /// The round the calls were made for.
    pub round: RoundId,
    /// The tournament of the round.
    pub tournament: TournamentId,
    /// The number of the round in its tournament.
    pub number: u32,
    /// The side whose agent made the calls.
    pub side: Side,
    /// Whether the round is finished.
    pub finished: bool,
    /// What the calls cost, in millionths of a US dollar.
    pub cost_micro_usd: u64,
}

/// The model calls of one round, one side and one model, added up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallGroup {
    /// The round the calls were made for.
    pub round: RoundId,
    /// The tournament of the round.
    pub tournament: TournamentId,
    /// The side whose agent made the calls.
    pub side: Side,
    /// The model that answered them.
    pub model: String,
    /// Their usage.
    pub totals: UsageTotals,
}

/// The tokens of one side in one bucket of a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BucketTokens {
    /// The position of the bucket from the start of the series; negative
    /// before it.
    pub bucket: i64,
    /// The side.
    pub side: Side,
    /// `total_tokens` of the calls of the side in the bucket.
    pub tokens: u64,
}

/// What a usage report is computed from: the record of the period, read in
/// one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageInputs {
    /// The period of the report.
    pub period: UsagePeriod,
    /// When the report is computed; it decides the month.
    pub now: Timestamp,
    /// The `seq` of the newest event of the stream.
    pub last_seq: Option<u64>,
    /// The tournament in scope (see the table of the module).
    pub tournament: Option<Tournament>,
    /// The rounds of `tournament` in the order they were played, with
    /// their usage.
    pub tournament_rounds: Vec<RoundRecord>,
    /// The rounds of the period, with their usage: the round, the rounds
    /// of the tournament, or the rounds opened in the month.
    pub period_rounds: Vec<RoundRecord>,
    /// The calls of the period.
    pub period_calls: Vec<CallGroup>,
    /// The calls received in the month, whatever the period.
    pub month_calls: Vec<CallGroup>,
    /// The prepaid credits the referee is told; `None` when it is told
    /// none.
    pub credits: Option<ApiCredits>,
    /// The calls received since `credits` start, by round and side; empty
    /// without credits.
    pub credit_costs: Vec<SideCost>,
    /// The configuration of `tournament`, of the tournament of every round
    /// of the period and of every call received in the month or counted
    /// against the credits.
    pub configs: HashMap<TournamentId, TournamentConfig>,
    /// The tokens of the period by bucket: by slice of the round for
    /// `round`, by day for `month`; unused for `tournament`.
    pub buckets: Vec<BucketTokens>,
    /// The newest calls of the period, newest first.
    pub recent_calls: Vec<UsageCall>,
    /// The tournaments created in the period: in the month for `month`,
    /// the tournament in scope otherwise.
    pub tournament_count: u32,
}

/// The first instant of the UTC calendar month of `now`, and the first
/// instant of the next month.
#[must_use]
pub fn month_of(now: Timestamp) -> (Timestamp, Timestamp) {
    let first = |year: i32, month: u32| {
        NaiveDate::from_ymd_opt(year, month, 1)
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .map(|start| start.and_utc())
    };
    let (next_year, next_month) = if now.month() == 12 {
        (now.year().saturating_add(1), 1)
    } else {
        (now.year(), now.month() + 1)
    };

    match (first(now.year(), now.month()), first(next_year, next_month)) {
        (Some(start), Some(end)) => (start, end),
        // Only at the limits of the calendar.
        _ => (now, now),
    }
}

/// A day, the bucket of the series of `period=month`.
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// The length of the time buckets of a round of `config`.
#[must_use]
pub fn time_bucket_ms(config: Option<&TournamentConfig>) -> u64 {
    UsageSeries::time_bucket_ms(
        config.map_or(TournamentConfig::DEFAULT_MAX_ROUND_DURATION_MS, |config| {
            config.max_round_duration_ms
        }),
    )
}

impl UsageInputs {
    /// The report, as `docs/read-api.md` defines it.
    #[must_use]
    pub fn report(&self) -> UsageReport {
        let (period_start, period_end) = month_of(self.now);
        let totals = sum_by_side(&self.period_calls);
        let month = sum_by_side(&self.month_calls).total;
        let by_model = by_model(&self.period_calls);

        let counted: Vec<&RoundRecord> = self
            .period_rounds
            .iter()
            .filter(|record| record.counts())
            .collect();
        let resolved = count(counted.iter().filter(|record| record.is_resolved()));
        let blue_tokens = counted
            .iter()
            .map(|record| record.usage.blue.total_tokens)
            .fold(0, u64::saturating_add);

        let used_micro_usd = self
            .month_calls
            .iter()
            .filter(|group| self.model_on_api_credits(group.tournament, group.side, &group.model))
            .map(|group| group.totals.cost_micro_usd)
            .fold(0, u64::saturating_add);

        UsageReport {
            period: self.period,
            generated_at: self.now,
            last_seq: self.last_seq,
            tournament: self.tournament.clone(),
            tournament_count: self.tournament_count,
            round_count: count(self.period_rounds.iter()),
            totals,
            overview: UsageOverview {
                round: self.overview_round(),
                tournament: self.tournament.as_ref().map(|_| {
                    let mut usage = UsageBySide::default();
                    for record in &self.tournament_rounds {
                        usage.merge(&record.usage);
                    }
                    usage.total
                }),
                month,
            },
            blue_tokens_per_resolved_round: tokens_per_resolved_round(blue_tokens, resolved),
            series: self.series(period_start, period_end),
            blue_efficiency: self.blue_efficiency(&by_model),
            by_model,
            budget: CreditBudget {
                period_start,
                period_end,
                used_micro_usd,
                included_micro_usd: None,
                projected_micro_usd: CreditBudget::project(
                    used_micro_usd,
                    period_start,
                    period_end,
                    self.now,
                ),
                balance: self.credits.map(|credits| self.balance(credits)),
            },
            recent_calls: self
                .recent_calls
                .iter()
                .take(UsageReport::MAX_RECENT_CALLS)
                .cloned()
                .collect(),
            rounds: match self.period {
                UsagePeriod::Round => &self.period_rounds,
                UsagePeriod::Tournament | UsagePeriod::Month => &self.tournament_rounds,
            }
            .iter()
            .map(RoundRecord::summary)
            .collect(),
        }
    }

    /// Whether `side` of round `number` of `tournament` is a model played on
    /// the API credits. In a tournament that alternates roles, each side is
    /// played by the model of the round.
    fn on_api_credits(&self, tournament: TournamentId, number: u32, side: Side) -> bool {
        self.configs
            .get(&tournament)
            .and_then(|config| {
                config
                    .players_in_round(number)
                    .ai(side)
                    .map(|player| player.connection)
            })
            .is_some_and(|connection| connection == Connection::ApiCredits)
    }

    /// Whether `model` playing `side` in `tournament` is played on the API
    /// credits: the connection of the player of that side with that model,
    /// in either order when the tournament alternates roles.
    fn model_on_api_credits(&self, tournament: TournamentId, side: Side, model: &str) -> bool {
        let Some(config) = self.configs.get(&tournament) else {
            return false;
        };
        let orders: &[u32] = if config.alternate_roles {
            &[1, 2]
        } else {
            &[1]
        };
        let players: Vec<_> = orders
            .iter()
            .filter_map(|number| config.players_in_round(*number).ai(side).cloned())
            .collect();
        players
            .iter()
            .find(|player| player.model == model)
            .or_else(|| players.first())
            .is_some_and(|player| player.connection == Connection::ApiCredits)
    }

    /// The prepaid credits: the calls received since they start from a side
    /// played on the API credits, and among their rounds the finished ones,
    /// whose average cost is the cost of those calls divided by their
    /// number.
    fn balance(&self, credits: ApiCredits) -> CreditBalance {
        let mut used_micro_usd: u64 = 0;
        let mut finished: HashSet<RoundId> = HashSet::new();
        let mut finished_cost: u64 = 0;
        for cost in self
            .credit_costs
            .iter()
            .filter(|cost| self.on_api_credits(cost.tournament, cost.number, cost.side))
        {
            used_micro_usd = used_micro_usd.saturating_add(cost.cost_micro_usd);
            if cost.finished {
                finished.insert(cost.round);
                finished_cost = finished_cost.saturating_add(cost.cost_micro_usd);
            }
        }

        CreditBalance::new(
            credits.since,
            credits.amount_micro_usd,
            used_micro_usd,
            count(finished.iter()),
            finished_cost,
            self.now,
        )
    }

    /// The round of `overview.round`: the round of the report, or the
    /// latest round of the tournament.
    fn overview_round(&self) -> Option<UsageTotals> {
        let round = match self.period {
            UsagePeriod::Round => self.period_rounds.first(),
            UsagePeriod::Tournament | UsagePeriod::Month => self.tournament_rounds.last(),
        };
        round.map(|record| record.usage.total)
    }

    /// The token chart of the period.
    fn series(&self, month_start: Timestamp, month_end: Timestamp) -> UsageSeries {
        match self.period {
            UsagePeriod::Round => {
                let config = self
                    .tournament
                    .as_ref()
                    .map(|tournament| &tournament.config);
                let bucket_ms = time_bucket_ms(config);
                let Some(record) = self.period_rounds.first() else {
                    return UsageSeries {
                        bucket_ms: Some(bucket_ms),
                        ..UsageSeries::empty(UsageBucket::Time)
                    };
                };
                let round = &record.round;
                let end = round.finished_at.unwrap_or(self.now);
                UsageSeries {
                    bucket: UsageBucket::Time,
                    bucket_ms: Some(bucket_ms),
                    points: dense_points(
                        round.opened_at,
                        bucket_ms,
                        last_bucket(round.opened_at, end, bucket_ms, UsageSeries::MAX_POINTS),
                        &self.buckets,
                    ),
                }
            }
            UsagePeriod::Tournament => UsageSeries {
                bucket: UsageBucket::Round,
                bucket_ms: None,
                points: self
                    .tournament_rounds
                    .iter()
                    .map(|record| UsagePoint {
                        start: record.round.opened_at,
                        round_number: Some(record.round.number),
                        red_tokens: record.usage.red.total_tokens,
                        blue_tokens: record.usage.blue.total_tokens,
                    })
                    .collect(),
            },
            UsagePeriod::Month => {
                let days = u64::try_from((month_end - month_start).num_days()).unwrap_or(1);
                UsageSeries {
                    bucket: UsageBucket::Day,
                    bucket_ms: None,
                    points: dense_points(
                        month_start,
                        DAY_MS,
                        last_bucket(month_start, self.now, DAY_MS, days),
                        &self.buckets,
                    ),
                }
            }
        }
    }

    /// One entry per model Blue plays in the tournament of the report or in
    /// a round of the period, over the rounds of the period that count. In a
    /// tournament that alternates roles both models defend, each in its
    /// rounds.
    fn blue_efficiency(&self, by_model: &[ModelUsage]) -> Vec<ModelEfficiency> {
        let blue_models = |tournament: TournamentId| -> Vec<String> {
            self.configs
                .get(&tournament)
                .map(|config| {
                    let mut models: Vec<String> = [1, 2]
                        .into_iter()
                        .filter(|number| *number == 1 || config.alternate_roles)
                        .filter_map(|number| {
                            config
                                .players_in_round(number)
                                .ai(Side::Blue)
                                .map(|player| player.model.clone())
                        })
                        .collect();
                    models.dedup();
                    models
                })
                .unwrap_or_default()
        };
        let blue_model = |record: &RoundRecord| -> Option<String> {
            let recorded = record.players.as_ref().map(|players| players.blue.ai());
            match recorded {
                Some(player) => player.map(|player| player.model.clone()),
                None => self
                    .configs
                    .get(&record.round.tournament_id)
                    .and_then(|config| {
                        config
                            .players_in_round(record.round.number)
                            .ai(Side::Blue)
                            .map(|player| player.model.clone())
                    }),
            }
        };

        let empty = |model: String| ModelEfficiency {
            model,
            rounds: 0,
            resolved: 0,
            tokens: 0,
            tokens_per_resolved_round: None,
        };

        let mut efficiency: BTreeMap<String, ModelEfficiency> = BTreeMap::new();
        let tournaments: BTreeSet<TournamentId> = self
            .tournament
            .iter()
            .map(|tournament| tournament.id)
            .chain(
                self.period_rounds
                    .iter()
                    .map(|record| record.round.tournament_id),
            )
            .collect();
        for model in tournaments.into_iter().flat_map(blue_models) {
            efficiency
                .entry(model.clone())
                .or_insert_with(|| empty(model));
        }
        for record in self.period_rounds.iter().filter(|record| record.counts()) {
            let Some(model) = blue_model(record) else {
                continue;
            };
            let stats = efficiency
                .entry(model.clone())
                .or_insert_with(|| empty(model));
            stats.rounds = stats.rounds.saturating_add(1);
            if record.is_resolved() {
                stats.resolved = stats.resolved.saturating_add(1);
            }
            stats.tokens = stats.tokens.saturating_add(record.usage.blue.total_tokens);
        }

        // The models with calls in the order of `by_model`, then the others
        // by id (the order of the map).
        let mut ordered: Vec<ModelEfficiency> = by_model
            .iter()
            .filter_map(|usage| efficiency.remove(&usage.model))
            .collect();
        ordered.extend(efficiency.into_values());
        for stats in &mut ordered {
            stats.tokens_per_resolved_round =
                tokens_per_resolved_round(stats.tokens, stats.resolved);
        }
        ordered
    }
}

/// The calls added up by side.
fn sum_by_side(groups: &[CallGroup]) -> UsageBySide {
    let mut usage = UsageBySide::default();
    for group in groups {
        add(&mut usage, group.side, &group.totals);
    }
    usage
}

/// Adds `totals` to `side` and to the total.
fn add(usage: &mut UsageBySide, side: Side, totals: &UsageTotals) {
    match side {
        Side::Red => usage.red.merge(totals),
        Side::Blue => usage.blue.merge(totals),
    }
    usage.total.merge(totals);
}

/// The calls added up by model, largest `total_tokens` first, then by id.
fn by_model(groups: &[CallGroup]) -> Vec<ModelUsage> {
    let mut models: BTreeMap<&str, UsageBySide> = BTreeMap::new();
    for group in groups {
        add(
            models.entry(&group.model).or_default(),
            group.side,
            &group.totals,
        );
    }
    let mut models: Vec<ModelUsage> = models
        .into_iter()
        .map(|(model, usage)| ModelUsage {
            model: model.to_owned(),
            usage,
        })
        .collect();
    // Stable: equal totals keep the order of the ids.
    models.sort_by_key(|model| std::cmp::Reverse(model.usage.total.total_tokens));
    models
}

/// The number of items, as the `u32` of the contract.
fn count<T>(items: impl Iterator<Item = T>) -> u32 {
    u32::try_from(items.count()).unwrap_or(u32::MAX)
}

/// The bucket of `end` in a series that starts at `start`, between the first
/// bucket and the last of `max_points`.
fn last_bucket(start: Timestamp, end: Timestamp, bucket_ms: u64, max_points: u64) -> u64 {
    let elapsed = u64::try_from((end - start).num_milliseconds()).unwrap_or(0);
    (elapsed / bucket_ms.max(1)).min(max_points.saturating_sub(1))
}

/// The points of a series from the bucket that starts at `start` to bucket
/// `last`, empty ones included. A call before the first bucket counts in
/// the first one, a call after the last in the last one.
fn dense_points(
    start: Timestamp,
    bucket_ms: u64,
    last: u64,
    buckets: &[BucketTokens],
) -> Vec<UsagePoint> {
    let step = TimeDelta::milliseconds(i64::try_from(bucket_ms).unwrap_or(i64::MAX));
    let mut points: Vec<UsagePoint> = (0..=last)
        .map(|k| UsagePoint {
            start: start + step * i32::try_from(k).unwrap_or(i32::MAX),
            round_number: None,
            red_tokens: 0,
            blue_tokens: 0,
        })
        .collect();

    for bucket in buckets {
        let index = u64::try_from(bucket.bucket).unwrap_or(0).min(last);
        let Some(point) = usize::try_from(index)
            .ok()
            .and_then(|index| points.get_mut(index))
        else {
            continue;
        };
        let side = match bucket.side {
            Side::Red => &mut point.red_tokens,
            Side::Blue => &mut point.blue_tokens,
        };
        *side = side.saturating_add(bucket.tokens);
    }
    points
}

/// Reads the record of the period of `query` in one snapshot, as of `now`,
/// and computes its report, with the balance of `credits` when the referee
/// is told prepaid credits.
///
/// # Errors
///
/// [`ReadError::RoundNotFound`] and [`ReadError::TournamentNotFound`] for
/// an id that names nothing, [`ReadError::Db`] when the record cannot be
/// read.
pub async fn report(
    db: &PgPool,
    query: UsageQuery,
    now: Timestamp,
    credits: Option<ApiCredits>,
) -> Result<UsageReport, ReadError> {
    let inputs = load(db, query, now, credits).await?;
    Ok(inputs.report())
}

/// Reads what the report of `query` is computed from.
///
/// # Errors
///
/// As [`report`].
pub async fn load(
    db: &PgPool,
    query: UsageQuery,
    now: Timestamp,
    credits: Option<ApiCredits>,
) -> Result<UsageInputs, ReadError> {
    let (month_start, month_end) = month_of(now);
    let mut tx = super::snapshot(db).await?;

    // The scope: the round of the report, and the tournament in scope.
    let round = match query.period {
        UsagePeriod::Round => match query.round_id {
            Some(id) => Some(
                rounds::find(&mut *tx, id)
                    .await?
                    .ok_or(ReadError::RoundNotFound(id))?,
            ),
            None => rounds::latest(&mut *tx).await?.map(|stored| stored.round),
        },
        UsagePeriod::Tournament | UsagePeriod::Month => None,
    };
    let tournament_id = match query.period {
        UsagePeriod::Round => round.as_ref().map(|round| round.tournament_id),
        UsagePeriod::Tournament => match query.tournament_id {
            Some(id) => Some(id),
            None => queries::latest_tournament(&mut *tx, None).await?,
        },
        UsagePeriod::Month => {
            queries::latest_tournament(&mut *tx, Some((month_start, month_end))).await?
        }
    };
    let tournament = match tournament_id {
        Some(id) => Some(
            tournaments::find(&mut *tx, id)
                .await?
                .ok_or(ReadError::TournamentNotFound(id))?,
        ),
        None => None,
    };

    // The rounds of the tournament, with their usage.
    let mut tournament_rounds = Vec::new();
    let mut tournament_calls = Vec::new();
    if let Some(tournament) = &tournament {
        (tournament_rounds, tournament_calls) =
            super::records(&mut tx, RoundScope::Tournament(tournament.id)).await?;
    }

    // The rounds and the calls of the period.
    let (period_rounds, period_calls) = match query.period {
        UsagePeriod::Round => {
            let id = round.as_ref().map(|round| round.id);
            (
                tournament_rounds
                    .iter()
                    .filter(|record| Some(record.round.id) == id)
                    .cloned()
                    .collect(),
                tournament_calls
                    .iter()
                    .filter(|group| Some(group.round) == id)
                    .cloned()
                    .collect(),
            )
        }
        UsagePeriod::Tournament => (tournament_rounds.clone(), tournament_calls.clone()),
        UsagePeriod::Month => {
            let scope = RoundScope::OpenedBetween(month_start, month_end);
            let (records, _) = super::records(&mut tx, scope).await?;
            (records, Vec::new())
        }
    };
    let month_calls =
        queries::call_groups(&mut *tx, CallScope::ReceivedBetween(month_start, month_end)).await?;
    let period_calls = match query.period {
        UsagePeriod::Month => month_calls.clone(),
        UsagePeriod::Round | UsagePeriod::Tournament => period_calls,
    };

    // The series, the recent calls and the counts.
    let period_scope = match (query.period, &round, &tournament) {
        (UsagePeriod::Round, Some(round), _) => Some(CallScope::Round(round.id)),
        (UsagePeriod::Tournament, _, Some(tournament)) => {
            Some(CallScope::Tournament(tournament.id))
        }
        (UsagePeriod::Month, _, _) => Some(CallScope::ReceivedBetween(month_start, month_end)),
        _ => None,
    };
    let buckets = match (query.period, &round) {
        (UsagePeriod::Round, Some(round)) => {
            let config = tournament.as_ref().map(|tournament| &tournament.config);
            queries::tokens_by_bucket(
                &mut *tx,
                CallScope::Round(round.id),
                round.opened_at,
                time_bucket_ms(config),
            )
            .await?
        }
        (UsagePeriod::Month, _) => {
            queries::tokens_by_bucket(
                &mut *tx,
                CallScope::ReceivedBetween(month_start, month_end),
                month_start,
                DAY_MS,
            )
            .await?
        }
        _ => Vec::new(),
    };
    let recent_calls = match period_scope {
        Some(scope) => {
            let limit = u32::try_from(UsageReport::MAX_RECENT_CALLS).unwrap_or(u32::MAX);
            queries::recent_calls(&mut *tx, scope, limit).await?
        }
        None => Vec::new(),
    };
    let tournament_count = match query.period {
        UsagePeriod::Month => {
            queries::count_tournaments_created(&mut *tx, month_start, month_end).await?
        }
        UsagePeriod::Round | UsagePeriod::Tournament => u32::from(tournament.is_some()),
    };
    let last_seq = events::newest_seq(&mut *tx).await?;
    let credit_costs = match credits {
        Some(credits) => queries::costs_since(&mut *tx, credits.since).await?,
        None => Vec::new(),
    };

    // The configurations the credits and the efficiency need.
    let mut configs: HashMap<TournamentId, TournamentConfig> = HashMap::new();
    if let Some(tournament) = &tournament {
        configs.insert(tournament.id, tournament.config.clone());
    }
    let others: BTreeSet<TournamentId> = month_calls
        .iter()
        .map(|group| group.tournament)
        .chain(
            period_rounds
                .iter()
                .map(|record| record.round.tournament_id),
        )
        .chain(credit_costs.iter().map(|cost| cost.tournament))
        .filter(|id| !configs.contains_key(id))
        .collect();
    for id in others {
        if let Some(other) = tournaments::find(&mut *tx, id).await? {
            configs.insert(id, other.config);
        }
    }

    tx.commit().await.map_err(DbError::from)?;

    Ok(UsageInputs {
        period: query.period,
        now,
        last_seq,
        tournament,
        tournament_rounds,
        period_rounds,
        period_calls,
        month_calls,
        credits,
        credit_costs,
        configs,
        buckets,
        recent_calls,
        tournament_count,
    })
}

/// The usage of each round of `calls`.
pub(crate) fn usage_by_round(calls: &[CallGroup]) -> HashMap<RoundId, UsageBySide> {
    let mut usage: HashMap<RoundId, UsageBySide> = HashMap::new();
    for group in calls {
        add(
            usage.entry(group.round).or_default(),
            group.side,
            &group.totals,
        );
    }
    usage
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;

    use common::read_api::{
        AiPlayer, BluePlayer, Connection, CreditBudget, RedPlayer, RoundOutcome, Tournament,
        TournamentConfig, UsageBucket, UsageBySide, UsageCall, UsagePeriod, UsageReport,
        UsageSeries, UsageTotals,
    };
    use common::{DiagnosisOutcome, LlmUsage, Phase, Side, TournamentId};
    use sqlx::types::Uuid;

    use super::{
        by_model, dense_points, last_bucket, month_of, time_bucket_ms, ApiCredits, BucketTokens,
        CallGroup, SideCost, UsageInputs,
    };
    use crate::read_api::rounds::tests::{at, attacked, graded, round};
    use crate::read_api::rounds::RoundRecord;

    const SONNET: &str = "claude-sonnet-5-5";
    const OPUS: &str = "claude-opus-5-5";
    const HAIKU: &str = "claude-haiku-5-5";

    /// The tournament of the rounds of `rounds::tests`: Sonnet against Opus,
    /// on the API credits.
    pub(crate) fn tournament() -> Tournament {
        Tournament::new(
            TournamentId(Uuid::from_u128(1000)),
            TournamentConfig::new(
                RedPlayer::Ai(AiPlayer::new(SONNET)),
                BluePlayer::Ai(AiPlayer::new(OPUS)),
            ),
            at("2026-12-07T14:40:00Z"),
            None,
            None,
        )
    }

    fn totals(tokens: u64) -> UsageTotals {
        UsageTotals {
            calls: 1,
            input_tokens: tokens,
            total_tokens: tokens,
            duration_ms: 1000,
            cost_micro_usd: tokens * 10,
            ..UsageTotals::default()
        }
    }

    fn group(record: &RoundRecord, side: Side, model: &str, tokens: u64) -> CallGroup {
        CallGroup {
            round: record.round.id,
            tournament: record.round.tournament_id,
            side,
            model: model.to_owned(),
            totals: totals(tokens),
        }
    }

    /// `record` with the usage of `groups`.
    fn with_usage(mut record: RoundRecord, groups: &[CallGroup]) -> RoundRecord {
        record.usage = UsageBySide::default();
        for group in groups.iter().filter(|group| group.round == record.round.id) {
            super::add(&mut record.usage, group.side, &group.totals);
        }
        record
    }

    fn call(seq: u64, record: &RoundRecord, side: Side, time: &str) -> UsageCall {
        UsageCall {
            seq,
            at: at(time),
            usage: LlmUsage {
                round_id: record.round.id,
                side,
                model: OPUS.to_owned(),
                input_tokens: 10,
                output_tokens: 1,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 0,
                duration_ms: 100,
                cost_micro_usd: 50,
            },
        }
    }

    /// A tournament with a round recovered (1), a round lost (2) and a round
    /// being played (3), as of 15:07.
    fn rounds() -> (Vec<RoundRecord>, Vec<CallGroup>) {
        let won = attacked(Side::Blue, vec![graded(1, DiagnosisOutcome::Correct)]);
        let lost = RoundRecord {
            round: round(2, Phase::Finished, Some(Side::Red)),
            ..attacked(Side::Red, vec![graded(1, DiagnosisOutcome::Wrong)])
        };
        let mut running = RoundRecord::new(round(3, Phase::InProgress, None));
        running.round.opened_at = at("2026-12-07T15:05:00Z");

        let groups = vec![
            group(&won, Side::Red, SONNET, 100),
            group(&won, Side::Blue, OPUS, 3000),
            group(&lost, Side::Red, SONNET, 200),
            group(&lost, Side::Blue, OPUS, 2000),
            group(&lost, Side::Blue, HAIKU, 500),
            group(&running, Side::Red, SONNET, 300),
            group(&running, Side::Blue, OPUS, 4000),
        ];
        let records = [won, lost, running]
            .into_iter()
            .map(|record| with_usage(record, &groups))
            .collect();
        (records, groups)
    }

    /// The inputs of the report of the tournament of [`rounds`].
    pub(crate) fn tournament_inputs() -> UsageInputs {
        let (records, groups) = rounds();
        let tournament = tournament();

        UsageInputs {
            period: UsagePeriod::Tournament,
            now: at("2026-12-07T15:07:00Z"),
            last_seq: Some(316),
            configs: HashMap::from([(tournament.id, tournament.config.clone())]),
            tournament: Some(tournament),
            tournament_rounds: records.clone(),
            period_rounds: records,
            period_calls: groups.clone(),
            month_calls: groups,
            credits: None,
            credit_costs: Vec::new(),
            buckets: Vec::new(),
            recent_calls: Vec::new(),
            tournament_count: 1,
        }
    }

    fn empty_inputs(period: UsagePeriod) -> UsageInputs {
        UsageInputs {
            period,
            now: at("2026-12-07T15:07:00Z"),
            last_seq: None,
            tournament: None,
            tournament_rounds: Vec::new(),
            period_rounds: Vec::new(),
            period_calls: Vec::new(),
            month_calls: Vec::new(),
            credits: None,
            credit_costs: Vec::new(),
            configs: HashMap::new(),
            buckets: Vec::new(),
            recent_calls: Vec::new(),
            tournament_count: 0,
        }
    }

    /// One dollar of prepaid credits from the opening of the tournament of
    /// [`rounds`], 27 minutes before its reports.
    fn credits() -> ApiCredits {
        ApiCredits {
            amount_micro_usd: 1_000_000,
            since: at("2026-12-07T14:40:00Z"),
        }
    }

    /// `groups` by round and side, as `costs_since` reads them, each round
    /// finished as `records` say.
    fn costs(groups: &[CallGroup], records: &[RoundRecord]) -> Vec<SideCost> {
        let mut costs: Vec<SideCost> = Vec::new();
        for group in groups {
            let finished = records.iter().any(|record| {
                record.round.id == group.round && record.round.phase == Phase::Finished
            });
            match costs
                .iter_mut()
                .find(|cost| cost.round == group.round && cost.side == group.side)
            {
                Some(cost) => cost.cost_micro_usd += group.totals.cost_micro_usd,
                None => costs.push(SideCost {
                    round: group.round,
                    tournament: group.tournament,
                    number: records
                        .iter()
                        .find(|record| record.round.id == group.round)
                        .map_or(1, |record| record.round.number),
                    side: group.side,
                    finished,
                    cost_micro_usd: group.totals.cost_micro_usd,
                }),
            }
        }
        costs
    }

    /// [`tournament_inputs`] with the prepaid credits of [`credits`]: every
    /// call of the tournament counts against them.
    pub(crate) fn credited_inputs() -> UsageInputs {
        let mut inputs = tournament_inputs();
        inputs.credits = Some(credits());
        inputs.credit_costs = costs(&inputs.month_calls, &inputs.tournament_rounds);
        inputs
    }

    #[test]
    fn the_month_is_the_utc_calendar_month() {
        assert_eq!(
            month_of(at("2026-12-07T15:07:00Z")),
            (at("2026-12-01T00:00:00Z"), at("2027-01-01T00:00:00Z"))
        );
        assert_eq!(
            month_of(at("2027-02-01T00:00:00Z")),
            (at("2027-02-01T00:00:00Z"), at("2027-03-01T00:00:00Z"))
        );
        assert_eq!(
            month_of(at("2027-02-28T23:59:59.999999Z")),
            (at("2027-02-01T00:00:00Z"), at("2027-03-01T00:00:00Z"))
        );
        // An offset is only another way to write an instant in UTC.
        assert_eq!(
            month_of(at("2026-12-01T00:30:00+01:00")),
            (at("2026-11-01T00:00:00Z"), at("2026-12-01T00:00:00Z"))
        );
    }

    #[test]
    fn time_buckets_follow_the_longest_round_of_the_tournament() {
        let short = TournamentConfig {
            max_round_duration_ms: 90_000,
            ..TournamentConfig::default()
        };

        assert_eq!(time_bucket_ms(None), 10_000);
        assert_eq!(time_bucket_ms(Some(&TournamentConfig::default())), 10_000);
        assert_eq!(time_bucket_ms(Some(&short)), 2000);
    }

    #[test]
    fn the_last_bucket_is_the_one_of_the_end_within_the_bounds() {
        let start = at("2026-12-07T15:05:00Z");

        assert_eq!(
            last_bucket(start, at("2026-12-07T15:07:00Z"), 10_000, 60),
            12
        );
        assert_eq!(
            last_bucket(start, at("2026-12-07T15:07:09.999Z"), 10_000, 60),
            12
        );
        assert_eq!(last_bucket(start, start, 10_000, 60), 0);
        // A clock behind the opening, a round stuck for an hour.
        assert_eq!(
            last_bucket(start, at("2026-12-07T15:00:00Z"), 10_000, 60),
            0
        );
        assert_eq!(
            last_bucket(start, at("2026-12-07T16:05:00Z"), 10_000, 60),
            59
        );
        assert_eq!(last_bucket(start, start, 0, 0), 0);
    }

    #[test]
    fn a_series_is_dense_and_puts_stray_calls_in_its_first_or_last_bucket() {
        let start = at("2026-12-07T15:05:00Z");
        let buckets = [
            BucketTokens {
                bucket: -3,
                side: Side::Red,
                tokens: 5,
            },
            BucketTokens {
                bucket: 1,
                side: Side::Blue,
                tokens: 40,
            },
            BucketTokens {
                bucket: 1,
                side: Side::Red,
                tokens: 7,
            },
            BucketTokens {
                bucket: 9,
                side: Side::Blue,
                tokens: 100,
            },
        ];

        let points = dense_points(start, 10_000, 3, &buckets);

        let starts: Vec<_> = points.iter().map(|point| point.start).collect();
        assert_eq!(
            starts,
            [
                start,
                at("2026-12-07T15:05:10Z"),
                at("2026-12-07T15:05:20Z"),
                at("2026-12-07T15:05:30Z")
            ]
        );
        let tokens: Vec<_> = points
            .iter()
            .map(|point| (point.red_tokens, point.blue_tokens))
            .collect();
        assert_eq!(tokens, [(5, 0), (7, 40), (0, 0), (0, 100)]);
        assert!(points.iter().all(|point| point.round_number.is_none()));
    }

    #[test]
    fn models_come_largest_first_then_by_id() {
        let (_, groups) = rounds();

        let models = by_model(&groups);

        let order: Vec<(&str, u64)> = models
            .iter()
            .map(|model| (model.model.as_str(), model.usage.total.total_tokens))
            .collect();
        assert_eq!(order, [(OPUS, 9000), (SONNET, 600), (HAIKU, 500)]);
        assert_eq!(models[1].usage.red.calls, 3);
        assert_eq!(models[1].usage.blue.calls, 0);

        let tie = [
            CallGroup {
                model: "b".to_owned(),
                ..groups[0].clone()
            },
            CallGroup {
                model: "a".to_owned(),
                ..groups[0].clone()
            },
        ];
        let ids: Vec<String> = by_model(&tie).into_iter().map(|m| m.model).collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn the_report_of_a_tournament_adds_up_its_rounds() {
        let inputs = tournament_inputs();

        let report = inputs.report();

        assert_eq!(report.period, UsagePeriod::Tournament);
        assert_eq!(report.generated_at, inputs.now);
        assert_eq!(report.last_seq, Some(316));
        assert_eq!((report.tournament_count, report.round_count), (1, 3));
        assert_eq!(report.totals.red.total_tokens, 600);
        assert_eq!(report.totals.blue.total_tokens, 9500);
        assert_eq!(report.overview.tournament, Some(report.totals.total));
        // The latest round of the tournament: the one being played.
        assert_eq!(report.overview.round.unwrap().total_tokens, 4300);
        assert_eq!(report.overview.month, report.totals.total);

        // One point per round, the running one included.
        assert_eq!(report.series.bucket, UsageBucket::Round);
        assert_eq!(report.series.bucket_ms, None);
        let points: Vec<_> = report
            .series
            .points
            .iter()
            .map(|point| (point.round_number, point.red_tokens, point.blue_tokens))
            .collect();
        assert_eq!(
            points,
            [
                (Some(1), 100, 3000),
                (Some(2), 200, 2500),
                (Some(3), 300, 4000)
            ]
        );

        // Rounds 1 and 2 count, round 3 does not yet: Blue spent 5500
        // tokens over them and resolved one.
        assert_eq!(report.blue_tokens_per_resolved_round, Some(5500));
        assert_eq!(report.blue_efficiency.len(), 1);
        let opus = &report.blue_efficiency[0];
        assert_eq!(
            (opus.model.as_str(), opus.rounds, opus.resolved, opus.tokens),
            (OPUS, 2, 1, 5500)
        );
        assert_eq!(opus.tokens_per_resolved_round, Some(5500));

        let outcomes: Vec<_> = report.rounds.iter().map(|round| round.outcome).collect();
        assert_eq!(
            outcomes,
            [
                Some(RoundOutcome::Recovered),
                Some(RoundOutcome::InProgressTimedOut),
                None
            ]
        );
        assert!(report.rounds.iter().all(|round| round.keeps_the_secret()));
    }

    #[test]
    fn the_report_of_a_round_is_about_that_round_only() {
        let mut inputs = tournament_inputs();
        let lost = inputs.tournament_rounds[1].clone();
        inputs.period = UsagePeriod::Round;
        inputs.period_rounds = vec![lost.clone()];
        inputs
            .period_calls
            .retain(|group| group.round == lost.round.id);
        inputs.buckets = vec![
            BucketTokens {
                bucket: 3,
                side: Side::Red,
                tokens: 200,
            },
            BucketTokens {
                bucket: 70,
                side: Side::Blue,
                tokens: 2500,
            },
        ];

        let report = inputs.report();

        assert_eq!(report.round_count, 1);
        assert_eq!(report.totals.total.total_tokens, 2700);
        assert_eq!(report.overview.round, Some(report.totals.total));
        assert_eq!(report.overview.tournament.unwrap().total_tokens, 10_100);
        assert_eq!(report.rounds, [lost.summary()]);
        // Ten-second slices from 14:45 to the slice of the end, 14:55.
        assert_eq!(report.series.bucket, UsageBucket::Time);
        assert_eq!(report.series.bucket_ms, Some(10_000));
        assert_eq!(report.series.points.len(), 60);
        assert_eq!(report.series.points[3].red_tokens, 200);
        assert_eq!(report.series.points[59].blue_tokens, 2500);
        // Lost: counted, not resolved.
        assert_eq!(report.blue_efficiency[0].rounds, 1);
        assert_eq!(report.blue_efficiency[0].tokens_per_resolved_round, None);
        assert_eq!(report.blue_tokens_per_resolved_round, None);
    }

    #[test]
    fn the_series_of_a_round_being_played_ends_at_the_slice_of_now() {
        let mut inputs = tournament_inputs();
        let running = inputs.tournament_rounds[2].clone();
        inputs.period = UsagePeriod::Round;
        inputs.period_rounds = vec![running];

        let report = inputs.report();

        // From 15:05:00 to 15:07:00: thirteen slices of ten seconds.
        assert_eq!(report.series.points.len(), 13);
        assert_eq!(report.overview.round.unwrap().total_tokens, 4300);
        // Not finished: not counted, but Blue's model is listed.
        assert_eq!(report.blue_efficiency[0].rounds, 0);
        assert_eq!(report.rounds[0].attack, None);
    }

    #[test]
    fn the_report_of_the_month_counts_credits_of_the_api_credits_only() {
        let mut inputs = tournament_inputs();
        let (records, _) = rounds();
        // A second tournament, whose Red plays on a `claude -p` session and
        // whose Blue is the runbook.
        let other = TournamentId(Uuid::from_u128(2000));
        let mut other_round = RoundRecord::new(round(1, Phase::Finished, Some(Side::Red)));
        other_round.round.tournament_id = other;
        other_round.round.id = common::RoundId(Uuid::from_u128(2001));
        let session = CallGroup {
            round: other_round.round.id,
            tournament: other,
            side: Side::Red,
            model: SONNET.to_owned(),
            totals: totals(700),
        };
        inputs.configs.insert(
            other,
            TournamentConfig::new(
                RedPlayer::Ai(AiPlayer {
                    model: SONNET.to_owned(),
                    connection: Connection::ClaudeCodeSession,
                }),
                BluePlayer::Runbook,
            ),
        );
        inputs.period = UsagePeriod::Month;
        inputs.month_calls.push(session.clone());
        inputs.period_calls.push(session);
        inputs.period_rounds = records.into_iter().chain([other_round]).collect();
        inputs.tournament_count = 2;
        inputs.buckets = vec![
            BucketTokens {
                bucket: 0,
                side: Side::Red,
                tokens: 700,
            },
            BucketTokens {
                bucket: 6,
                side: Side::Red,
                tokens: 600,
            },
            BucketTokens {
                bucket: 6,
                side: Side::Blue,
                tokens: 9500,
            },
        ];

        let report = inputs.report();

        assert_eq!((report.tournament_count, report.round_count), (2, 4));
        assert_eq!(report.totals.total.total_tokens, 10_800);
        assert_eq!(report.overview.month, report.totals.total);
        // The `claude -p` session uses no credits.
        assert_eq!(report.budget.used_micro_usd, 10 * 10_100);
        assert_eq!(report.budget.included_micro_usd, None);
        // No prepaid credits: the month alone.
        assert_eq!(report.budget.balance, None);
        assert_eq!(report.budget.period_start, at("2026-12-01T00:00:00Z"));
        assert_eq!(report.budget.period_end, at("2027-01-01T00:00:00Z"));
        assert_eq!(
            report.budget.projected_micro_usd,
            CreditBudget::project(
                10 * 10_100,
                report.budget.period_start,
                report.budget.period_end,
                inputs.now
            )
        );
        // One point per day, from the 1st to the 7th.
        assert_eq!(report.series.bucket, UsageBucket::Day);
        assert_eq!(report.series.points.len(), 7);
        assert_eq!(report.series.points[0].red_tokens, 700);
        assert_eq!(report.series.points[6].start, at("2026-12-07T00:00:00Z"));
        // The runbook round counts in the card, for no model.
        assert_eq!(report.blue_tokens_per_resolved_round, Some(5500));
        assert_eq!(report.blue_efficiency.len(), 1);
        assert_eq!(report.blue_efficiency[0].rounds, 2);
        // The rounds of the table are those of the tournament in scope.
        assert_eq!(report.rounds.len(), 3);
    }

    /// A finished round of a second tournament, whose Red plays on a
    /// `claude -p` session, with its call: no credits.
    fn session_round(inputs: &mut UsageInputs) -> CallGroup {
        let other = TournamentId(Uuid::from_u128(2000));
        let mut record = RoundRecord::new(round(1, Phase::Finished, Some(Side::Red)));
        record.round.tournament_id = other;
        record.round.id = common::RoundId(Uuid::from_u128(2001));
        inputs.configs.insert(
            other,
            TournamentConfig::new(
                RedPlayer::Ai(AiPlayer {
                    model: SONNET.to_owned(),
                    connection: Connection::ClaudeCodeSession,
                }),
                BluePlayer::Runbook,
            ),
        );
        let session = CallGroup {
            round: record.round.id,
            tournament: other,
            side: Side::Red,
            model: SONNET.to_owned(),
            totals: totals(700),
        };
        inputs
            .credit_costs
            .extend(costs(std::slice::from_ref(&session), &[record]));
        session
    }

    #[test]
    fn the_balance_counts_the_calls_on_the_api_credits_since_they_start() {
        let mut inputs = credited_inputs();
        session_round(&mut inputs);

        let report = inputs.report();

        let balance = report.budget.balance.unwrap();
        assert_eq!(balance.since, credits().since);
        assert_eq!(balance.amount_micro_usd, 1_000_000);
        // Every call of the tournament, the round being played included;
        // the `claude -p` session uses no credits.
        assert_eq!(balance.used_micro_usd, 10 * 10_100);
        assert_eq!(balance.left_micro_usd, 1_000_000 - 101_000);
        // 101,000 in 27 minutes.
        assert_eq!(balance.used_per_day_micro_usd, Some(5_386_666));
        // The won and the lost rounds, 31,000 and 27,000: the round being
        // played is not finished, the session round used no credits.
        assert_eq!(balance.rounds_finished, 2);
        assert_eq!(balance.used_per_round_micro_usd, Some(29_000));
        assert_eq!(balance.rounds_left, Some(31));
        // The month goes on next to the balance.
        assert_eq!(report.budget.used_micro_usd, 10 * 10_100);
        assert_eq!(report.budget.included_micro_usd, None);
    }

    #[test]
    fn the_balance_has_no_average_before_a_round_on_the_credits_is_finished() {
        let mut inputs = credited_inputs();
        let running = inputs.tournament_rounds[2].round.id;
        inputs.credit_costs.retain(|cost| cost.round == running);
        session_round(&mut inputs);

        let balance = inputs.report().budget.balance.unwrap();

        assert_eq!(balance.used_micro_usd, 43_000);
        assert_eq!(balance.left_micro_usd, 957_000);
        assert!(balance.used_per_day_micro_usd.is_some());
        assert_eq!(balance.rounds_finished, 0);
        assert_eq!(balance.used_per_round_micro_usd, None);
        assert_eq!(balance.rounds_left, None);
    }

    #[test]
    fn the_balance_is_the_same_whatever_the_period() {
        let tournament = credited_inputs().report().budget;
        let mut round = credited_inputs();
        round.period = UsagePeriod::Round;
        round.period_rounds.truncate(1);
        let mut month = credited_inputs();
        month.period = UsagePeriod::Month;

        assert!(tournament.balance.is_some());
        assert_eq!(round.report().budget, tournament);
        assert_eq!(month.report().budget, tournament);
    }

    #[test]
    fn blue_models_without_calls_come_after_the_others_by_id() {
        let mut inputs = tournament_inputs();
        let other = TournamentId(Uuid::from_u128(2000));
        let mut other_round = RoundRecord::new(round(1, Phase::Finished, Some(Side::Red)));
        other_round.round.tournament_id = other;
        inputs.configs.insert(
            other,
            TournamentConfig::new(
                RedPlayer::Random { seed: Some(1) },
                BluePlayer::Ai(AiPlayer::new("a-local-model")),
            ),
        );
        inputs.period_rounds.push(other_round);

        let report = inputs.report();

        let models: Vec<&str> = report
            .blue_efficiency
            .iter()
            .map(|efficiency| efficiency.model.as_str())
            .collect();
        assert_eq!(models, [OPUS, "a-local-model"]);
        // Its round had no attack: it does not count.
        assert_eq!(report.blue_efficiency[1].rounds, 0);
    }

    #[test]
    fn recent_calls_are_kept_up_to_the_bound() {
        let mut inputs = tournament_inputs();
        let record = inputs.tournament_rounds[2].clone();
        inputs.recent_calls = (0..30)
            .rev()
            .map(|seq| call(seq, &record, Side::Blue, "2026-12-07T15:06:00Z"))
            .collect();

        let report = inputs.report();

        assert_eq!(report.recent_calls.len(), UsageReport::MAX_RECENT_CALLS);
        assert_eq!(report.recent_calls[0].seq, 29);
    }

    #[test]
    fn with_nothing_played_the_reports_are_empty_but_served() {
        for period in [
            UsagePeriod::Round,
            UsagePeriod::Tournament,
            UsagePeriod::Month,
        ] {
            let report = empty_inputs(period).report();

            assert_eq!(report.tournament, None);
            assert_eq!((report.tournament_count, report.round_count), (0, 0));
            assert_eq!(report.totals, UsageBySide::default());
            assert_eq!(report.overview.round, None);
            assert_eq!(report.overview.tournament, None);
            assert_eq!(report.overview.month, UsageTotals::default());
            assert_eq!(report.blue_tokens_per_resolved_round, None);
            assert!(report.by_model.is_empty());
            assert!(report.blue_efficiency.is_empty());
            assert!(report.recent_calls.is_empty());
            assert!(report.rounds.is_empty());
            assert_eq!(report.budget.used_micro_usd, 0);
            assert_eq!(report.budget.projected_micro_usd, Some(0));
            assert_eq!(report.budget.balance, None);

            // With prepaid credits, all of them are left.
            let credited = UsageInputs {
                credits: Some(credits()),
                ..empty_inputs(period)
            };
            let balance = credited.report().budget.balance.unwrap();
            assert_eq!(
                (balance.used_micro_usd, balance.left_micro_usd),
                (0, 1_000_000)
            );
            assert_eq!(balance.used_per_day_micro_usd, Some(0));
            assert_eq!(balance.rounds_finished, 0);
            assert_eq!(balance.rounds_left, None);
        }

        let round = empty_inputs(UsagePeriod::Round).report().series;
        let tournament = empty_inputs(UsagePeriod::Tournament).report().series;
        let month = empty_inputs(UsagePeriod::Month).report().series;
        assert_eq!(
            round,
            UsageSeries {
                bucket_ms: Some(10_000),
                ..UsageSeries::empty(UsageBucket::Time)
            }
        );
        assert_eq!(tournament, UsageSeries::empty(UsageBucket::Round));
        assert_eq!(month.points.len(), 7);
        assert!(month
            .points
            .iter()
            .all(|point| point.red_tokens + point.blue_tokens == 0));
    }
}
