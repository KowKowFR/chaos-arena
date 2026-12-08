//! Token usage: the totals every screen reads and the report of
//! `GET /api/usage`.

use serde::{Deserialize, Serialize};

use super::{RoundSummary, Tournament, PERIOD_PARAM, ROUND_ID_PARAM, TOURNAMENT_ID_PARAM};
use crate::wire::wire_names;
use crate::{LlmUsage, RoundId, Side, Timestamp, TournamentId};

/// The usage of a set of model calls, added up.
///
/// Every field is the sum of the field of the same name over the calls
/// ([`LlmUsage`]), so the totals of a round are exactly the sum of its calls.
/// `total_tokens` is the sum of the four token counts: it is the number the
/// screens call "tokens".
///
/// ```json
/// {
///   "calls": 14,
///   "input_tokens": 43680,
///   "output_tokens": 3360,
///   "cache_creation_input_tokens": 0,
///   "cache_read_input_tokens": 25200,
///   "total_tokens": 72240,
///   "duration_ms": 30100,
///   "cost_micro_usd": 246960
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UsageTotals {
    /// Number of model calls.
    pub calls: u64,
    /// Input tokens that were neither written to nor read from the cache.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Input tokens written to the prompt cache.
    pub cache_creation_input_tokens: u64,
    /// Input tokens read from the prompt cache.
    pub cache_read_input_tokens: u64,
    /// All the tokens: input, output, cache writes and cache reads.
    pub total_tokens: u64,
    /// Time spent waiting for the models, in milliseconds.
    pub duration_ms: u64,
    /// Estimated cost in millionths of a US dollar: the sum of the estimates
    /// the agents reported, not an invoice.
    pub cost_micro_usd: u64,
}

impl UsageTotals {
    /// Adds one model call.
    pub const fn record(&mut self, call: &LlmUsage) {
        self.calls = self.calls.saturating_add(1);
        self.input_tokens = self.input_tokens.saturating_add(call.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(call.output_tokens);
        self.cache_creation_input_tokens = self
            .cache_creation_input_tokens
            .saturating_add(call.cache_creation_input_tokens);
        self.cache_read_input_tokens = self
            .cache_read_input_tokens
            .saturating_add(call.cache_read_input_tokens);
        self.total_tokens = self.total_tokens.saturating_add(call.total_tokens());
        self.duration_ms = self.duration_ms.saturating_add(call.duration_ms);
        self.cost_micro_usd = self.cost_micro_usd.saturating_add(call.cost_micro_usd);
    }

    /// Adds other totals to these.
    pub const fn merge(&mut self, other: &Self) {
        self.calls = self.calls.saturating_add(other.calls);
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_creation_input_tokens = self
            .cache_creation_input_tokens
            .saturating_add(other.cache_creation_input_tokens);
        self.cache_read_input_tokens = self
            .cache_read_input_tokens
            .saturating_add(other.cache_read_input_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
        self.duration_ms = self.duration_ms.saturating_add(other.duration_ms);
        self.cost_micro_usd = self.cost_micro_usd.saturating_add(other.cost_micro_usd);
    }
}

/// Usage split between the two sides, with their sum.
///
/// `total` is always `red` plus `blue`, field by field: it is sent so that no
/// reader has to add the sides up.
///
/// ```json
/// {
///   "red": { "calls": 2, "total_tokens": 12100, "...": "..." },
///   "blue": { "calls": 14, "total_tokens": 49300, "...": "..." },
///   "total": { "calls": 16, "total_tokens": 61400, "...": "..." }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UsageBySide {
    /// The calls of Red's agent.
    pub red: UsageTotals,
    /// The calls of Blue's agent.
    pub blue: UsageTotals,
    /// The calls of both agents.
    pub total: UsageTotals,
}

impl UsageBySide {
    /// The totals of these calls.
    #[must_use]
    pub fn from_calls<'a>(calls: impl IntoIterator<Item = &'a LlmUsage>) -> Self {
        let mut usage = Self::default();
        for call in calls {
            usage.record(call);
        }
        usage
    }

    /// Adds one model call to its side and to the total.
    pub const fn record(&mut self, call: &LlmUsage) {
        match call.side {
            Side::Red => self.red.record(call),
            Side::Blue => self.blue.record(call),
        }
        self.total.record(call);
    }

    /// Adds other totals to these, side by side.
    pub const fn merge(&mut self, other: &Self) {
        self.red.merge(&other.red);
        self.blue.merge(&other.blue);
        self.total.merge(&other.total);
    }

    /// The totals of one side.
    #[must_use]
    pub const fn side(&self, side: Side) -> &UsageTotals {
        match side {
            Side::Red => &self.red,
            Side::Blue => &self.blue,
        }
    }
}

/// Tokens spent per resolved round: `tokens` divided by `resolved`, rounded
/// down; `None` when no round was resolved.
///
/// The one definition behind every "tokens per resolved round" of the API.
/// `tokens` are the `total_tokens` Blue spent over a set of finished rounds
/// in which an attack was applied, the lost ones included, and `resolved` is
/// the number of those rounds that ended as
/// [`RoundOutcome::Recovered`](super::RoundOutcome::Recovered). Lower is
/// better.
#[must_use]
pub const fn tokens_per_resolved_round(tokens: u64, resolved: u32) -> Option<u64> {
    if resolved == 0 {
        None
    } else {
        Some(tokens / resolved as u64)
    }
}

/// The period of a [`UsageReport`]: the `period` query parameter of
/// `GET /api/usage`.
///
/// In JSON and in the URL: `"round"`, `"tournament"` or `"month"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum UsagePeriod {
    /// One round.
    Round,
    /// One tournament.
    Tournament,
    /// The current calendar month, in UTC.
    Month,
}

wire_names!(UsagePeriod as "usage period" {
    Round => "round",
    Tournament => "tournament",
    Month => "month",
});

/// The query parameters of `GET /api/usage`.
///
/// | Parameter | Meaning |
/// | --- | --- |
/// | `period` | Required. |
/// | `round_id` | Only with `period=round`: the round to report on. Left out: the latest round the referee opened. |
/// | `tournament_id` | Only with `period=tournament`: the tournament to report on. Left out: the latest tournament created. |
///
/// An id given with another period is an `invalid_request`. With
/// `period=month` the report is always about the current month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::IntoParams))]
#[cfg_attr(feature = "openapi", into_params(parameter_in = Query))]
pub struct UsageQuery {
    /// The period to report on: `round`, `tournament` or `month`.
    pub period: UsagePeriod,
    /// The round, only with `period=round`. Left out: the latest round the
    /// referee opened.
    pub round_id: Option<RoundId>,
    /// The tournament, only with `period=tournament`. Left out: the latest
    /// tournament created.
    pub tournament_id: Option<TournamentId>,
}

impl UsageQuery {
    /// The latest round, the latest tournament or the current month.
    #[must_use]
    pub const fn latest(period: UsagePeriod) -> Self {
        Self {
            period,
            round_id: None,
            tournament_id: None,
        }
    }

    /// The usage of one round.
    #[must_use]
    pub const fn round(id: RoundId) -> Self {
        Self {
            period: UsagePeriod::Round,
            round_id: Some(id),
            tournament_id: None,
        }
    }

    /// The usage of one tournament.
    #[must_use]
    pub const fn tournament(id: TournamentId) -> Self {
        Self {
            period: UsagePeriod::Tournament,
            round_id: None,
            tournament_id: Some(id),
        }
    }

    /// Whether each id comes with the period it belongs to.
    #[must_use]
    pub const fn is_consistent(&self) -> bool {
        let round_ok = self.round_id.is_none() || matches!(self.period, UsagePeriod::Round);
        let tournament_ok =
            self.tournament_id.is_none() || matches!(self.period, UsagePeriod::Tournament);
        round_ok && tournament_ok
    }

    /// The query string, without the question mark: the parameters that are
    /// set, e.g. `period=tournament&tournament_id=0193a0c2-...`.
    #[must_use]
    pub fn to_query_string(&self) -> String {
        let mut query = format!("{PERIOD_PARAM}={}", self.period);
        if let Some(id) = self.round_id {
            query.push_str(&format!("&{ROUND_ID_PARAM}={id}"));
        }
        if let Some(id) = self.tournament_id {
            query.push_str(&format!("&{TOURNAMENT_ID_PARAM}={id}"));
        }
        query
    }
}

/// The grand totals of the three periods, whatever the period of the report.
///
/// The usage card of the Live screen shows the round, the tournament and the
/// month together; this is what lets it make one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UsageOverview {
    /// The round the report is about with `period=round`, otherwise the
    /// latest round of [`UsageReport::tournament`]. `null` when there is
    /// none.
    pub round: Option<UsageTotals>,
    /// [`UsageReport::tournament`]. `null` when there is none.
    pub tournament: Option<UsageTotals>,
    /// The current calendar month, in UTC: the month of
    /// [`UsageReport::budget`].
    pub month: UsageTotals,
}

/// What one point of a [`UsageSeries`] covers.
///
/// In JSON: `"time"`, `"round"` or `"day"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum UsageBucket {
    /// A slice of the round, [`UsageSeries::bucket_ms`] long. The series of
    /// `period=round`.
    Time,
    /// One round of the tournament. The series of `period=tournament`.
    Round,
    /// One day of the month, in UTC. The series of `period=month`.
    Day,
}

wire_names!(UsageBucket as "usage bucket" {
    Time => "time",
    Round => "round",
    Day => "day",
});

/// One point of a [`UsageSeries`]: the tokens of one bucket.
///
/// ```json
/// { "start": "2026-12-07T14:45:10Z", "round_number": null, "red_tokens": 2210, "blue_tokens": 0 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UsagePoint {
    /// When the bucket starts: the round's opening plus a whole number of
    /// [`UsageSeries::bucket_ms`] (`time`), the opening of the round
    /// (`round`), or midnight UTC (`day`).
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub start: Timestamp,
    /// The number of the round for a `round` bucket; `null` for the others.
    pub round_number: Option<u32>,
    /// `total_tokens` of Red's calls in the bucket.
    pub red_tokens: u64,
    /// `total_tokens` of Blue's calls in the bucket.
    pub blue_tokens: u64,
}

/// The stacked Red and Blue token chart of the Usage screen.
///
/// The series is bounded: at most [`UsageSeries::MAX_POINTS`] points,
/// whatever the period, so it is never paginated.
///
/// - Every point holds the tokens of its own bucket, not a running sum. The
///   round chart draws a running sum; the UI adds the points up for it.
/// - A call belongs to the bucket in which the referee received its usage
///   record. With `time` buckets, a record received after the last bucket
///   counts in the last one.
/// - The series is dense and in chronological order: `time` and `day` series
///   have one point per bucket from the start of the period to the bucket of
///   [`UsageReport::generated_at`] (or the last bucket of a finished round),
///   empty buckets included; a `round` series has one point per round the
///   tournament has opened.
/// - The points add up to the `red` and `blue` `total_tokens` of
///   [`UsageReport::totals`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UsageSeries {
    /// What one point covers.
    pub bucket: UsageBucket,
    /// Length of a `time` bucket in milliseconds
    /// ([`UsageSeries::time_bucket_ms`]); `null` for the other buckets.
    pub bucket_ms: Option<u64>,
    /// The points, oldest first.
    pub points: Vec<UsagePoint>,
}

impl UsageSeries {
    /// The most points a series can hold. Enough for the 20 rounds of the
    /// longest tournament and the 31 days of the longest month; `time`
    /// buckets are sized to fit.
    pub const MAX_POINTS: u64 = 60;

    /// A series without any point.
    #[must_use]
    pub const fn empty(bucket: UsageBucket) -> Self {
        Self {
            bucket,
            bucket_ms: None,
            points: Vec::new(),
        }
    }

    /// The length of the `time` buckets of a round that may last
    /// `max_round_duration_ms`: the smallest whole number of seconds that
    /// covers the round in at most [`UsageSeries::MAX_POINTS`] buckets, and
    /// at least one second. Ten seconds for a ten-minute round.
    #[must_use]
    pub const fn time_bucket_ms(max_round_duration_ms: u64) -> u64 {
        let seconds = max_round_duration_ms.div_ceil(Self::MAX_POINTS * 1000);
        if seconds == 0 {
            1000
        } else {
            seconds.saturating_mul(1000)
        }
    }
}

/// The usage of one model over the period: one slice of the model donut.
///
/// The share of a model is its `usage.total.total_tokens` over the
/// `total.total_tokens` of [`UsageReport::totals`]; the sides that used it
/// are the ones whose `calls` is not zero.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ModelUsage {
    /// Identifier of the model, as the agents reported it.
    pub model: String,
    /// The calls answered by this model.
    pub usage: UsageBySide,
}

/// How efficient Blue is with one model: one bar of "Blue efficiency by
/// model".
///
/// A round counts for the model its tournament configures for Blue
/// ([`AiPlayer::model`](super::AiPlayer::model)); rounds played by the
/// runbook count for no model. Only finished rounds in which an attack was
/// applied are counted.
///
/// ```json
/// {
///   "model": "claude-opus-5-5",
///   "rounds": 6,
///   "resolved": 4,
///   "tokens": 275800,
///   "tokens_per_resolved_round": 68950
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ModelEfficiency {
    /// Identifier of Blue's model.
    pub model: String,
    /// Rounds counted. "Resolves 82 % of the rounds" is `resolved / rounds`.
    pub rounds: u32,
    /// Those that ended as
    /// [`RoundOutcome::Recovered`](super::RoundOutcome::Recovered).
    pub resolved: u32,
    /// `total_tokens` Blue spent in the counted rounds.
    pub tokens: u64,
    /// [`tokens_per_resolved_round`] of `tokens` and `resolved`; `null` when
    /// `resolved` is zero.
    pub tokens_per_resolved_round: Option<u64>,
}

/// The API credits: the budget card of the Usage screen and the credit bar
/// of the Live screen.
///
/// Two cases, whatever the period of the report:
///
/// - **The month.** The first five fields always describe the current
///   calendar month in UTC: the credits used in it, and the allowance of a
///   plan that would include credits every month. The referee has no
///   setting for such an allowance, so `included_micro_usd` is `null`.
/// - **Prepaid credits**, a balance that does not reset: `balance`, when
///   the referee is told the amount and the instant the calls count from.
///   `null` otherwise, and the screens then show the month alone.
///
/// ```json
/// {
///   "period_start": "2026-12-01T00:00:00Z",
///   "period_end": "2027-01-01T00:00:00Z",
///   "used_micro_usd": 23400000,
///   "included_micro_usd": null,
///   "projected_micro_usd": 93600000,
///   "balance": null
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreditBudget {
    /// First instant of the month.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub period_start: Timestamp,
    /// First instant of the next month: when a monthly allowance is reset.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub period_end: Timestamp,
    /// Credits used this month, in millionths of a US dollar: the
    /// `cost_micro_usd` of the calls the referee received in the month from
    /// players on the API credits. An estimate, like the costs it adds up.
    pub used_micro_usd: u64,
    /// The credits a plan includes per month. `null` when the referee was
    /// not told the amount, which it has no setting for: the screens then
    /// show the consumption of the month without a gauge.
    pub included_micro_usd: Option<u64>,
    /// Expected consumption at the end of the month
    /// ([`CreditBudget::project`]). `null` at the very start of the month.
    pub projected_micro_usd: Option<u64>,
    /// The prepaid credits: what is used and left of them, and how long
    /// they last at the pace so far. `null` when the referee is not told
    /// them.
    pub balance: Option<CreditBalance>,
}

impl CreditBudget {
    /// The end-of-month projection: the consumption so far, extended at the
    /// same average pace to the whole month.
    ///
    /// `used × (end − start) / (now − start)`, rounded down. `None` when
    /// `now` is not after `start`, or when the month is empty; `used` once
    /// `now` has reached `end`.
    #[must_use]
    pub fn project(
        used_micro_usd: u64,
        start: Timestamp,
        end: Timestamp,
        now: Timestamp,
    ) -> Option<u64> {
        let month = u128::try_from((end - start).num_milliseconds()).ok()?;
        let elapsed = u128::try_from((now - start).num_milliseconds()).ok()?;
        if month == 0 || elapsed == 0 {
            return None;
        }
        if elapsed >= month {
            return Some(used_micro_usd);
        }

        let projected = u128::from(used_micro_usd) * month / elapsed;
        Some(u64::try_from(projected).unwrap_or(u64::MAX))
    }
}

/// A day in milliseconds: the unit of
/// [`CreditBalance::used_per_day_micro_usd`].
const DAY_MS: u128 = 24 * 60 * 60 * 1000;

/// Prepaid API credits: an amount bought once, which does not reset, what
/// is used and left of it, and how long it lasts at the pace so far.
///
/// The referee is told the amount and the instant from which the calls
/// count against it. It knows the spending from the agents' estimates of
/// the cost of their calls: `used_micro_usd` and everything computed from
/// it are estimates, and the balance that counts is the one the provider
/// bills.
///
/// ```json
/// {
///   "since": "2026-12-08T00:00:00Z",
///   "amount_micro_usd": 200000000,
///   "used_micro_usd": 610000,
///   "left_micro_usd": 199390000,
///   "used_per_day_micro_usd": 1830000,
///   "rounds_finished": 6,
///   "used_per_round_micro_usd": 90000,
///   "rounds_left": 2215
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreditBalance {
    /// The instant from which the calls count against the credits.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub since: Timestamp,
    /// The credits bought, in millionths of a US dollar.
    pub amount_micro_usd: u64,
    /// Credits used since `since`: the `cost_micro_usd` of the calls the
    /// referee received since then from players on the API credits. An
    /// estimate, like the costs it adds up.
    pub used_micro_usd: u64,
    /// What is left: `amount_micro_usd` minus `used_micro_usd`, 0 once the
    /// estimate reaches the amount.
    pub left_micro_usd: u64,
    /// The pace of the spending: the credits used per day on average since
    /// `since` ([`CreditBalance::per_day`]). `null` until `since` is past.
    pub used_per_day_micro_usd: Option<u64>,
    /// The finished rounds the average cost of a round is taken over: those
    /// with calls counted in `used_micro_usd`.
    pub rounds_finished: u32,
    /// The credits a finished round used on average: what the calls of
    /// `rounds_finished` counted in `used_micro_usd` cost, divided by their
    /// number ([`CreditBalance::per_round`]). `null` when no round is
    /// finished.
    pub used_per_round_micro_usd: Option<u64>,
    /// How many rounds what is left pays for at that average
    /// ([`CreditBalance::rounds_left`]). `null` without an average, or when
    /// the average is zero.
    pub rounds_left: Option<u64>,
}

impl CreditBalance {
    /// The prepaid credits of `amount_micro_usd` counted from `since`, as of
    /// `now`: `used_micro_usd` used since then, of which
    /// `rounds_cost_micro_usd` by the calls of the `rounds_finished`
    /// rounds that are finished.
    #[must_use]
    pub fn new(
        since: Timestamp,
        amount_micro_usd: u64,
        used_micro_usd: u64,
        rounds_finished: u32,
        rounds_cost_micro_usd: u64,
        now: Timestamp,
    ) -> Self {
        let left_micro_usd = amount_micro_usd.saturating_sub(used_micro_usd);
        Self {
            since,
            amount_micro_usd,
            used_micro_usd,
            left_micro_usd,
            used_per_day_micro_usd: Self::per_day(used_micro_usd, since, now),
            rounds_finished,
            used_per_round_micro_usd: Self::per_round(rounds_cost_micro_usd, rounds_finished),
            rounds_left: Self::rounds_left(left_micro_usd, rounds_cost_micro_usd, rounds_finished),
        }
    }

    /// The spending per day: `used × 1 day / (now − since)`, rounded down.
    /// `None` when `now` is not after `since`.
    #[must_use]
    pub fn per_day(used_micro_usd: u64, since: Timestamp, now: Timestamp) -> Option<u64> {
        let elapsed = u128::try_from((now - since).num_milliseconds()).ok()?;
        if elapsed == 0 {
            return None;
        }
        let per_day = u128::from(used_micro_usd) * DAY_MS / elapsed;
        Some(u64::try_from(per_day).unwrap_or(u64::MAX))
    }

    /// The average cost of a round: `cost / rounds`, rounded down. `None`
    /// when `rounds` is 0.
    #[must_use]
    pub const fn per_round(rounds_cost_micro_usd: u64, rounds: u32) -> Option<u64> {
        if rounds == 0 {
            None
        } else {
            Some(rounds_cost_micro_usd / rounds as u64)
        }
    }

    /// How many rounds `left` pays for at the average cost of `rounds` that
    /// cost `rounds_cost` together: `left × rounds / rounds_cost`, rounded
    /// down. `None` when `rounds` or `rounds_cost` is 0: there is no average
    /// to divide by.
    #[must_use]
    pub fn rounds_left(
        left_micro_usd: u64,
        rounds_cost_micro_usd: u64,
        rounds: u32,
    ) -> Option<u64> {
        if rounds == 0 || rounds_cost_micro_usd == 0 {
            return None;
        }
        let left =
            u128::from(left_micro_usd) * u128::from(rounds) / u128::from(rounds_cost_micro_usd);
        Some(u64::try_from(left).unwrap_or(u64::MAX))
    }
}

/// One model call of the "recent calls" list.
///
/// ```json
/// {
///   "seq": 1287,
///   "at": "2026-12-07T14:47:31Z",
///   "usage": { "round_id": "0193a0c2-...", "side": "blue", "model": "claude-opus-5-5", "...": "..." }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UsageCall {
    /// The `seq` of the `llm.usage` event of the call.
    pub seq: u64,
    /// When the referee received the usage record.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub at: Timestamp,
    /// The record.
    pub usage: LlmUsage,
}

/// The response of `GET /api/usage`: everything the Usage screen shows for
/// one period, and what the usage card of the Live screen needs.
///
/// # Scope
///
/// | `period` | The report is about |
/// | --- | --- |
/// | `round` | the calls made for one round |
/// | `tournament` | the calls made for the rounds of one tournament |
/// | `month` | the calls the referee received in the current calendar month, in UTC |
///
/// When nothing has been played yet the report is still served: its totals
/// are zero, its lists are empty and `tournament` is `null`.
///
/// # Size
///
/// Every list is bounded, so the report is never paginated: `series` by
/// [`UsageSeries::MAX_POINTS`], `recent_calls` by
/// [`UsageReport::MAX_RECENT_CALLS`], `rounds` by the rounds of one
/// tournament, `by_model` and `blue_efficiency` by the number of models.
///
/// # Live updates
///
/// The report is a snapshot. `last_seq` says which events of the live stream
/// it already counts: a client that follows the stream adds the `llm.usage`
/// events whose `seq` is greater, and nothing twice. The current rate of
/// the Usage screen (tokens per second) is not a field: the UI derives it
/// from `recent_calls` and from the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UsageReport {
    /// The period of the report.
    pub period: UsagePeriod,
    /// When the report was computed.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub generated_at: Timestamp,
    /// The `seq` of the last event of the live stream the report takes into
    /// account. `null` when the stream has no event yet.
    pub last_seq: Option<u64>,
    /// The tournament in scope: the tournament of the round (`round`), the
    /// tournament itself (`tournament`), or the latest tournament created in
    /// the month (`month`). `null` when there is none.
    pub tournament: Option<Tournament>,
    /// Tournaments created in the period. `1` for a round or a tournament.
    pub tournament_count: u32,
    /// Rounds opened in the period, the running one included. `1` for a
    /// round.
    pub round_count: u32,
    /// The usage of the period.
    pub totals: UsageBySide,
    /// The grand totals of the three periods.
    pub overview: UsageOverview,
    /// [`tokens_per_resolved_round`] over the finished rounds of the period
    /// in which an attack was applied: the "tokens per won round" card.
    /// `null` when none of them was resolved.
    pub blue_tokens_per_resolved_round: Option<u64>,
    /// The token chart.
    pub series: UsageSeries,
    /// One entry per model that answered a call in the period, largest
    /// `total_tokens` first, then by model id.
    pub by_model: Vec<ModelUsage>,
    /// One entry per model Blue was configured with in the period, in the
    /// same order as `by_model`.
    pub blue_efficiency: Vec<ModelEfficiency>,
    /// The monthly API credits.
    pub budget: CreditBudget,
    /// The latest calls of the period, newest first, at most
    /// [`UsageReport::MAX_RECENT_CALLS`]. Older calls are not served.
    pub recent_calls: Vec<UsageCall>,
    /// The per-round table: the round itself (`round`), or the rounds of
    /// `tournament` in the order they were played (`tournament`, `month`).
    /// As everywhere, the attack of a round that is not finished is `null`.
    pub rounds: Vec<RoundSummary>,
}

impl UsageReport {
    /// The most calls [`recent_calls`](Self::recent_calls) can hold.
    pub const MAX_RECENT_CALLS: usize = 20;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        tokens_per_resolved_round, CreditBalance, CreditBudget, ModelEfficiency, UsageBucket,
        UsageBySide, UsageCall, UsageOverview, UsagePeriod, UsagePoint, UsageQuery, UsageReport,
        UsageSeries, UsageTotals,
    };
    use crate::read_api::samples;
    use crate::testing::{
        assert_json, assert_wire_names, round_id, timestamp, tournament_id, ROUND_ID, TOURNAMENT_ID,
    };
    use crate::{LlmUsage, Side};

    fn call(side: Side) -> LlmUsage {
        LlmUsage {
            round_id: round_id(),
            side,
            model: "claude-opus-5-5".to_owned(),
            input_tokens: 3120,
            output_tokens: 240,
            cache_creation_input_tokens: 500,
            cache_read_input_tokens: 1800,
            duration_ms: 2150,
            cost_micro_usd: 17640,
        }
    }

    #[test]
    fn usage_totals_json() {
        let mut totals = UsageTotals::default();
        totals.record(&call(Side::Blue));
        totals.record(&call(Side::Blue));

        assert_json(
            &totals,
            json!({
                "calls": 2,
                "input_tokens": 6240,
                "output_tokens": 480,
                "cache_creation_input_tokens": 1000,
                "cache_read_input_tokens": 3600,
                "total_tokens": 11320,
                "duration_ms": 4300,
                "cost_micro_usd": 35280
            }),
        );
    }

    #[test]
    fn totals_are_the_sum_of_the_calls() {
        let calls = [call(Side::Red), call(Side::Blue), call(Side::Blue)];
        let usage = UsageBySide::from_calls(&calls);

        assert_eq!(usage.red.calls, 1);
        assert_eq!(usage.blue.calls, 2);
        assert_eq!(usage.total.calls, 3);
        assert_eq!(
            usage.total.total_tokens,
            calls.iter().map(LlmUsage::total_tokens).sum::<u64>()
        );
        assert_eq!(
            usage.total.cost_micro_usd,
            calls.iter().map(|call| call.cost_micro_usd).sum::<u64>()
        );
        assert_eq!(usage.side(Side::Red), &usage.red);
        assert_eq!(usage.side(Side::Blue), &usage.blue);
    }

    #[test]
    fn total_tokens_is_the_sum_of_the_four_counts() {
        let usage = UsageBySide::from_calls(&[call(Side::Red), call(Side::Blue)]);

        for totals in [usage.red, usage.blue, usage.total] {
            assert_eq!(
                totals.total_tokens,
                totals.input_tokens
                    + totals.output_tokens
                    + totals.cache_creation_input_tokens
                    + totals.cache_read_input_tokens
            );
        }
    }

    #[test]
    fn total_is_red_plus_blue_after_a_merge() {
        let mut usage = UsageBySide::from_calls(&[call(Side::Red)]);
        usage.merge(&UsageBySide::from_calls(&[
            call(Side::Blue),
            call(Side::Blue),
        ]));

        let mut sum = usage.red;
        sum.merge(&usage.blue);

        assert_eq!(usage.total, sum);
        assert_eq!(usage.total.calls, 3);
    }

    #[test]
    fn totals_saturate_instead_of_overflowing() {
        let mut totals = UsageTotals {
            cost_micro_usd: u64::MAX,
            ..UsageTotals::default()
        };
        totals.record(&call(Side::Blue));

        assert_eq!(totals.cost_micro_usd, u64::MAX);
    }

    #[test]
    fn usage_by_side_json() {
        let usage = UsageBySide::default();
        let zero = json!({
            "calls": 0,
            "input_tokens": 0,
            "output_tokens": 0,
            "cache_creation_input_tokens": 0,
            "cache_read_input_tokens": 0,
            "total_tokens": 0,
            "duration_ms": 0,
            "cost_micro_usd": 0
        });

        assert_json(&usage, json!({ "red": zero, "blue": zero, "total": zero }));
    }

    #[test]
    fn tokens_per_resolved_round_is_a_floored_division() {
        assert_eq!(tokens_per_resolved_round(275_800, 4), Some(68_950));
        assert_eq!(tokens_per_resolved_round(10, 3), Some(3));
        assert_eq!(tokens_per_resolved_round(0, 2), Some(0));
        assert_eq!(tokens_per_resolved_round(275_800, 0), None);
    }

    #[test]
    fn period_and_bucket_wire_names() {
        assert_wire_names(&UsagePeriod::ALL, &["round", "tournament", "month"]);
        assert_wire_names(&UsageBucket::ALL, &["time", "round", "day"]);
    }

    #[test]
    fn usage_query_json() {
        assert_json(
            &UsageQuery::latest(UsagePeriod::Month),
            json!({ "period": "month", "round_id": null, "tournament_id": null }),
        );
        assert_json(
            &UsageQuery::round(round_id()),
            json!({ "period": "round", "round_id": ROUND_ID, "tournament_id": null }),
        );
        assert_json(
            &UsageQuery::tournament(tournament_id()),
            json!({ "period": "tournament", "round_id": null, "tournament_id": TOURNAMENT_ID }),
        );
    }

    #[test]
    fn usage_query_only_needs_its_period() {
        let query: UsageQuery = serde_json::from_value(json!({ "period": "round" })).unwrap();

        assert_eq!(query, UsageQuery::latest(UsagePeriod::Round));
        assert!(serde_json::from_value::<UsageQuery>(json!({})).is_err());
        assert!(serde_json::from_value::<UsageQuery>(json!({ "period": "year" })).is_err());
    }

    #[test]
    fn usage_query_string_holds_the_parameters_that_are_set() {
        assert_eq!(
            UsageQuery::latest(UsagePeriod::Month).to_query_string(),
            "period=month"
        );
        assert_eq!(
            UsageQuery::round(round_id()).to_query_string(),
            format!("period=round&round_id={ROUND_ID}")
        );
        assert_eq!(
            UsageQuery::tournament(tournament_id()).to_query_string(),
            format!("period=tournament&tournament_id={TOURNAMENT_ID}")
        );
    }

    #[test]
    fn an_id_must_come_with_its_own_period() {
        let round_for_a_month = UsageQuery {
            period: UsagePeriod::Month,
            ..UsageQuery::round(round_id())
        };
        let tournament_for_a_round = UsageQuery {
            period: UsagePeriod::Round,
            ..UsageQuery::tournament(tournament_id())
        };

        for period in UsagePeriod::ALL {
            assert!(UsageQuery::latest(period).is_consistent());
        }
        assert!(UsageQuery::round(round_id()).is_consistent());
        assert!(UsageQuery::tournament(tournament_id()).is_consistent());
        assert!(!round_for_a_month.is_consistent());
        assert!(!tournament_for_a_round.is_consistent());
    }

    #[test]
    fn time_buckets_cover_the_round_in_at_most_sixty_points() {
        assert_eq!(UsageSeries::time_bucket_ms(600_000), 10_000);
        assert_eq!(UsageSeries::time_bucket_ms(600_001), 11_000);
        assert_eq!(UsageSeries::time_bucket_ms(90_000), 2000);
        assert_eq!(UsageSeries::time_bucket_ms(60_000), 1000);
        assert_eq!(UsageSeries::time_bucket_ms(1), 1000);
        assert_eq!(UsageSeries::time_bucket_ms(0), 1000);

        for max in [1, 999, 60_000, 61_000, 600_000, 3_600_000, 86_400_000] {
            let bucket = UsageSeries::time_bucket_ms(max);
            assert_eq!(bucket % 1000, 0);
            assert!(max.div_ceil(bucket) <= UsageSeries::MAX_POINTS, "{max}");
        }
        assert_eq!(UsageSeries::time_bucket_ms(u64::MAX) % 1000, 0);
    }

    #[test]
    fn usage_series_json() {
        let series = UsageSeries {
            bucket: UsageBucket::Round,
            bucket_ms: None,
            points: vec![UsagePoint {
                start: timestamp("2026-12-07T14:45:00Z"),
                round_number: Some(7),
                red_tokens: 12_100,
                blue_tokens: 49_300,
            }],
        };

        assert_json(
            &series,
            json!({
                "bucket": "round",
                "bucket_ms": null,
                "points": [{
                    "start": "2026-12-07T14:45:00Z",
                    "round_number": 7,
                    "red_tokens": 12_100,
                    "blue_tokens": 49_300
                }]
            }),
        );
        assert_json(
            &UsageSeries::empty(UsageBucket::Day),
            json!({ "bucket": "day", "bucket_ms": null, "points": [] }),
        );
    }

    #[test]
    fn model_efficiency_json() {
        let efficiency = ModelEfficiency {
            model: "claude-opus-5-5".to_owned(),
            rounds: 6,
            resolved: 4,
            tokens: 275_800,
            tokens_per_resolved_round: tokens_per_resolved_round(275_800, 4),
        };

        assert_json(
            &efficiency,
            json!({
                "model": "claude-opus-5-5",
                "rounds": 6,
                "resolved": 4,
                "tokens": 275_800,
                "tokens_per_resolved_round": 68_950
            }),
        );
    }

    #[test]
    fn credit_budget_json() {
        let budget = CreditBudget {
            period_start: timestamp("2026-12-01T00:00:00Z"),
            period_end: timestamp("2027-01-01T00:00:00Z"),
            used_micro_usd: 23_400_000,
            included_micro_usd: None,
            projected_micro_usd: None,
            balance: None,
        };

        assert_json(
            &budget,
            json!({
                "period_start": "2026-12-01T00:00:00Z",
                "period_end": "2027-01-01T00:00:00Z",
                "used_micro_usd": 23_400_000,
                "included_micro_usd": null,
                "projected_micro_usd": null,
                "balance": null
            }),
        );
    }

    #[test]
    fn credit_balance_json() {
        let [balance, at_its_start] = samples::credit_balances();

        assert_json(
            &balance,
            json!({
                "since": "2026-12-08T00:00:00Z",
                "amount_micro_usd": 200_000_000,
                "used_micro_usd": 610_000,
                "left_micro_usd": 199_390_000,
                "used_per_day_micro_usd": 1_830_000,
                "rounds_finished": 6,
                "used_per_round_micro_usd": 90_000,
                "rounds_left": 2215
            }),
        );
        assert_json(
            &at_its_start,
            json!({
                "since": "2026-12-08T00:00:00Z",
                "amount_micro_usd": 200_000_000,
                "used_micro_usd": 0,
                "left_micro_usd": 200_000_000,
                "used_per_day_micro_usd": null,
                "rounds_finished": 0,
                "used_per_round_micro_usd": null,
                "rounds_left": null
            }),
        );
        // The month goes on next to the balance: $1.76 used in December, of
        // which $0.61 since the credits started.
        assert_json(
            &samples::prepaid_budget(),
            json!({
                "period_start": "2026-12-01T00:00:00Z",
                "period_end": "2027-01-01T00:00:00Z",
                "used_micro_usd": 1_760_000,
                "included_micro_usd": null,
                "projected_micro_usd": 7_440_000,
                "balance": serde_json::to_value(balance).unwrap()
            }),
        );
    }

    #[test]
    fn a_balance_is_what_is_left_of_the_amount_and_how_long_it_lasts() {
        let since = timestamp("2026-12-08T00:00:00Z");

        // Eight hours in: $0.61 used, $0.54 of it by six finished rounds.
        let balance = CreditBalance::new(
            since,
            200_000_000,
            610_000,
            6,
            540_000,
            timestamp("2026-12-08T08:00:00Z"),
        );

        assert_eq!(balance.since, since);
        assert_eq!(balance.amount_micro_usd, 200_000_000);
        assert_eq!(balance.used_micro_usd, 610_000);
        assert_eq!(balance.left_micro_usd, 199_390_000);
        // A third of a day: three times what was used.
        assert_eq!(balance.used_per_day_micro_usd, Some(1_830_000));
        assert_eq!(balance.rounds_finished, 6);
        assert_eq!(balance.used_per_round_micro_usd, Some(90_000));
        // 199.39 / 0.09 = 2215.4: rounded down.
        assert_eq!(balance.rounds_left, Some(2215));
    }

    #[test]
    fn a_balance_has_no_projection_before_its_first_finished_round() {
        let since = timestamp("2026-12-08T00:00:00Z");

        // A round being played has used credits; none is finished.
        let playing = CreditBalance::new(
            since,
            200_000_000,
            70_000,
            0,
            0,
            timestamp("2026-12-08T00:10:00Z"),
        );
        // At the very instant the credits start.
        let fresh = CreditBalance::new(since, 200_000_000, 0, 0, 0, since);
        // Credits that start later.
        let ahead = CreditBalance::new(
            since,
            200_000_000,
            0,
            0,
            0,
            timestamp("2026-12-07T15:07:00Z"),
        );

        assert_eq!(playing.left_micro_usd, 199_930_000);
        assert_eq!(playing.used_per_day_micro_usd, Some(10_080_000));
        assert_eq!(playing.used_per_round_micro_usd, None);
        assert_eq!(playing.rounds_left, None);
        for balance in [fresh, ahead] {
            assert_eq!(balance.left_micro_usd, 200_000_000);
            assert_eq!(balance.used_per_day_micro_usd, None);
            assert_eq!(balance.rounds_finished, 0);
            assert_eq!(balance.used_per_round_micro_usd, None);
            assert_eq!(balance.rounds_left, None);
        }
    }

    #[test]
    fn a_balance_used_up_has_nothing_left_and_no_round_left() {
        let balance = CreditBalance::new(
            timestamp("2026-12-08T00:00:00Z"),
            200_000_000,
            212_500_000,
            1000,
            200_000_000,
            timestamp("2027-01-08T00:00:00Z"),
        );

        assert_eq!(balance.left_micro_usd, 0);
        assert_eq!(balance.rounds_left, Some(0));
        assert_eq!(balance.used_per_round_micro_usd, Some(200_000));
        // 212.50 over 31 days.
        assert_eq!(balance.used_per_day_micro_usd, Some(6_854_838));
    }

    #[test]
    fn the_spending_per_day_is_the_average_pace_since_the_start() {
        let since = timestamp("2026-12-08T00:00:00Z");

        assert_eq!(
            CreditBalance::per_day(1_000_000, since, timestamp("2026-12-10T00:00:00Z")),
            Some(500_000)
        );
        // Rounded down.
        assert_eq!(
            CreditBalance::per_day(10, since, timestamp("2026-12-11T00:00:00Z")),
            Some(3)
        );
        assert_eq!(
            CreditBalance::per_day(0, since, timestamp("2026-12-11T00:00:00Z")),
            Some(0)
        );
        assert_eq!(CreditBalance::per_day(5, since, since), None);
        assert_eq!(
            CreditBalance::per_day(5, since, timestamp("2026-12-07T23:59:59Z")),
            None
        );
        assert_eq!(
            CreditBalance::per_day(u64::MAX, since, timestamp("2026-12-08T00:00:00.001Z")),
            Some(u64::MAX)
        );
    }

    #[test]
    fn the_cost_of_a_round_and_the_rounds_left_divide_by_the_finished_rounds() {
        assert_eq!(CreditBalance::per_round(540_000, 6), Some(90_000));
        assert_eq!(CreditBalance::per_round(10, 3), Some(3));
        assert_eq!(CreditBalance::per_round(0, 2), Some(0));
        assert_eq!(CreditBalance::per_round(540_000, 0), None);

        assert_eq!(
            CreditBalance::rounds_left(199_390_000, 540_000, 6),
            Some(2215)
        );
        // The exact average, not the rounded one: 10 left at 2.5 a round.
        assert_eq!(CreditBalance::rounds_left(10, 10, 4), Some(4));
        assert_eq!(CreditBalance::rounds_left(0, 540_000, 6), Some(0));
        assert_eq!(CreditBalance::rounds_left(199_390_000, 540_000, 0), None);
        assert_eq!(CreditBalance::rounds_left(199_390_000, 0, 6), None);
        assert_eq!(
            CreditBalance::rounds_left(u64::MAX, 1, u32::MAX),
            Some(u64::MAX)
        );
    }

    #[test]
    fn projection_extends_the_average_pace_to_the_whole_month() {
        let start = timestamp("2026-12-01T00:00:00Z");
        let end = timestamp("2027-01-01T00:00:00Z");

        // A quarter of the 31 days has passed: four times the consumption.
        assert_eq!(
            CreditBudget::project(1_000_000, start, end, timestamp("2026-12-08T18:00:00Z")),
            Some(4_000_000)
        );
        // Rounded down.
        assert_eq!(
            CreditBudget::project(10, start, end, timestamp("2026-12-04T00:00:00Z")),
            Some(103)
        );
        assert_eq!(
            CreditBudget::project(0, start, end, timestamp("2026-12-08T18:00:00Z")),
            Some(0)
        );
    }

    #[test]
    fn projection_is_unknown_at_the_start_and_final_at_the_end() {
        let start = timestamp("2026-12-01T00:00:00Z");
        let end = timestamp("2027-01-01T00:00:00Z");

        assert_eq!(CreditBudget::project(5, start, end, start), None);
        assert_eq!(
            CreditBudget::project(5, start, end, timestamp("2026-11-30T23:59:59Z")),
            None
        );
        assert_eq!(CreditBudget::project(5, start, start, start), None);
        assert_eq!(CreditBudget::project(5, start, end, end), Some(5));
        assert_eq!(
            CreditBudget::project(5, start, end, timestamp("2027-01-02T00:00:00Z")),
            Some(5)
        );
        assert_eq!(
            CreditBudget::project(u64::MAX, start, end, timestamp("2026-12-01T00:00:00.001Z")),
            Some(u64::MAX)
        );
    }

    #[test]
    fn usage_call_json() {
        let recorded = UsageCall {
            seq: 1287,
            at: timestamp("2026-12-07T14:47:31Z"),
            usage: LlmUsage {
                cache_creation_input_tokens: 0,
                ..call(Side::Blue)
            },
        };

        assert_json(
            &recorded,
            json!({
                "seq": 1287,
                "at": "2026-12-07T14:47:31Z",
                "usage": {
                    "round_id": ROUND_ID,
                    "side": "blue",
                    "model": "claude-opus-5-5",
                    "input_tokens": 3120,
                    "output_tokens": 240,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 1800,
                    "duration_ms": 2150,
                    "cost_micro_usd": 17640
                }
            }),
        );
    }

    #[test]
    fn an_empty_report_json() {
        let [_, _, empty] = samples::usage_reports();
        let zero = serde_json::to_value(UsageTotals::default()).unwrap();

        assert_json(
            &empty,
            json!({
                "period": "month",
                "generated_at": "2026-12-01T09:00:00Z",
                "last_seq": null,
                "tournament": null,
                "tournament_count": 0,
                "round_count": 0,
                "totals": { "red": zero, "blue": zero, "total": zero },
                "overview": { "round": null, "tournament": null, "month": zero },
                "blue_tokens_per_resolved_round": null,
                "series": {
                    "bucket": "day",
                    "bucket_ms": null,
                    "points": [{
                        "start": "2026-12-01T00:00:00Z",
                        "round_number": null,
                        "red_tokens": 0,
                        "blue_tokens": 0
                    }]
                },
                "by_model": [],
                "blue_efficiency": [],
                "budget": {
                    "period_start": "2026-12-01T00:00:00Z",
                    "period_end": "2027-01-01T00:00:00Z",
                    "used_micro_usd": 0,
                    "included_micro_usd": null,
                    "projected_micro_usd": 0,
                    "balance": null
                },
                "recent_calls": [],
                "rounds": []
            }),
        );
    }

    #[test]
    fn sample_reports_keep_the_invariants_of_the_contract() {
        for report in samples::usage_reports() {
            let UsageReport {
                totals,
                series,
                overview,
                ..
            } = &report;

            // `total` is `red` plus `blue`.
            let mut sum = totals.red;
            sum.merge(&totals.blue);
            assert_eq!(totals.total, sum);

            // The points of the series add up to the totals.
            let red: u64 = series.points.iter().map(|point| point.red_tokens).sum();
            let blue: u64 = series.points.iter().map(|point| point.blue_tokens).sum();
            assert_eq!(red, totals.red.total_tokens, "{:?}", report.period);
            assert_eq!(blue, totals.blue.total_tokens, "{:?}", report.period);
            assert!(series.points.len() as u64 <= UsageSeries::MAX_POINTS);
            assert_eq!(
                series.bucket_ms.is_some(),
                series.bucket == UsageBucket::Time
            );

            // The overview repeats the total of the period of the report.
            let of_period = match report.period {
                UsagePeriod::Round => overview.round,
                UsagePeriod::Tournament => overview.tournament,
                UsagePeriod::Month => Some(overview.month),
            };
            if report.tournament.is_some() {
                assert_eq!(of_period, Some(totals.total));
            }

            // The models add up to the totals too.
            let mut by_model = UsageBySide::default();
            for model in &report.by_model {
                by_model.merge(&model.usage);
            }
            assert_eq!(&by_model, totals);

            assert!(report.recent_calls.len() <= UsageReport::MAX_RECENT_CALLS);
            assert!(report
                .recent_calls
                .windows(2)
                .all(|pair| pair[0].seq > pair[1].seq));
            assert!(report.rounds.iter().all(|round| round.keeps_the_secret()));
            assert_eq!(
                report.budget.projected_micro_usd,
                CreditBudget::project(
                    report.budget.used_micro_usd,
                    report.budget.period_start,
                    report.budget.period_end,
                    report.generated_at
                )
            );
        }
    }

    #[test]
    fn sample_balances_keep_the_invariants_of_the_contract() {
        let budget = samples::prepaid_budget();
        let balances = samples::credit_balances();

        assert_eq!(budget.balance, Some(balances[0]));
        for balance in balances {
            assert_eq!(
                balance.left_micro_usd,
                balance.amount_micro_usd - balance.used_micro_usd
            );
            assert_eq!(
                balance.used_per_round_micro_usd.is_some(),
                balance.rounds_finished > 0
            );
            assert!(balance.rounds_left.is_none() || balance.used_per_round_micro_usd.is_some());
        }
    }

    #[test]
    fn overview_defaults_to_nothing_played() {
        assert_eq!(
            UsageOverview::default(),
            UsageOverview {
                round: None,
                tournament: None,
                month: UsageTotals::default(),
            }
        );
    }
}
