//! Every number of the round engine, in one place.
//!
//! **All of these are provisional.** The roadmap fixes three of them (SLOs
//! polled every 2 s, 60 s of green before the next round, a tournament that
//! stops when green is not reached within 3 minutes) and the contract one
//! (three diagnosis attempts). The others are choices of the engine, made
//! without a cluster to measure on; each says why it has its value. The SLO
//! thresholds come from the environment ([`Config`](crate::Config)) with
//! the defaults of [`SloThresholds`](super::SloThresholds).

use std::time::Duration;

use crate::round::RoundConfig;

/// How many diagnoses Blue may submit in a round: the three attempts of the
/// roadmap (M3-10). The schema enforces the same number
/// (`diagnoses_attempt_check`).
pub const DIAGNOSIS_ATTEMPTS: u8 = 3;

/// The longest a tool call may run once the engine allowed it; past it, the
/// call is answered as failed (`is_error`). 25 s: under the 30 s the agents
/// wait for an answer, so that one attempt of their client gets it, and
/// above the timeout of one request to the cluster (15 s) or one query to
/// Prometheus (12 s), so that it only cuts a tool that needed several slow
/// requests. It also bounds how long the cleanup of a round waits for the
/// calls still running when the round ended.
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(25);

/// Red's tool calls per round: see [`Settings::red_call_budget`].
pub const RED_CALL_BUDGET: u32 = 12;

/// The tunables of the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// How often the SLO series are read, during a tournament: the 2 s of
    /// M3-11. Every reading taken while a round is played is published as
    /// `slo.sample`.
    pub slo_poll_interval: Duration,
    /// How long the SLOs must stay green in `open` before Red's turn: what
    /// "calm" means. 10 s: five readings in a row. Each reading covers the
    /// last 30 s of traffic, so the round starts after at least 40 s without
    /// a failure or a slow window. Between two rounds the cleanup already
    /// waited for a minute of green, so this is mostly instant there; it
    /// matters for the first round of a tournament.
    pub calm_period: Duration,
    /// How long the SLOs must stay green in `recovering` before the round is
    /// recovered and Blue wins. 10 s, like the calm: one green reading could
    /// be a lucky window on a flapping service.
    pub recovery_period: Duration,
    /// How long the SLOs must stay green between two rounds before the next
    /// one is opened: the 60 s of M3-12. 60 s of green readings cover about
    /// 90 s of clean traffic.
    pub green_period: Duration,
    /// How long after the end of a round the green period may take to come:
    /// the 3 minutes of M3-12. Past it the tournament stops. Also the time
    /// the first round of a tournament waits for the load generator, and the
    /// time a cleanup may take to remove the fault of its round.
    pub green_timeout: Duration,
    /// How long the engine waits before it tries a failed step again: a
    /// transition the database refused, the removal of a fault the cluster
    /// refused.
    pub retry_delay: Duration,
    /// How often the faults that could not be removed are tried again, once
    /// the round that applied them is over.
    pub sweep_interval: Duration,
    /// The longest `GET /agents/rounds/current` is held, whatever `wait_ms`
    /// asks: under the 30 s an agent waits for an answer on top of
    /// `wait_ms`, and short enough that a request held through a shutdown
    /// is not missed for long.
    pub max_wait: Duration,
    /// Red's tool calls per round: observation calls in its `attack` phase,
    /// to look at the cluster before it chooses (refused calls count too).
    /// 12: a sweep of the three services (`pods`, `events`, one `promql`
    /// per service, `logs` of each, a `describe` or two) fits, and it fits
    /// in the phase: a call answers in a second or two, a model answer
    /// takes 5 to 15 s, so a Red that reads the results between two
    /// batches of calls gets four to six answers in its two minutes. Fewer
    /// than Blue's 30: Red only scouts, it has nothing to find. Blue's
    /// budget is in the tournament configuration.
    pub red_call_budget: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            slo_poll_interval: Duration::from_secs(2),
            calm_period: Duration::from_secs(10),
            recovery_period: Duration::from_secs(10),
            green_period: Duration::from_secs(60),
            green_timeout: Duration::from_secs(3 * 60),
            retry_delay: Duration::from_secs(2),
            sweep_interval: Duration::from_secs(30),
            max_wait: Duration::from_secs(25),
            red_call_budget: RED_CALL_BUDGET,
        }
    }
}

/// The timeouts of the four phases for rounds that last `max_round_duration`
/// at most: the `max_round_duration_ms` of the tournament configuration.
///
/// The configuration gives one duration; the state machine has four
/// timeouts. They are split in tenths, as the defaults of
/// [`RoundConfig`]: 1 for `open`, 2 for `attack`, 5 for `in_progress` and the
/// rest for `recovering`, so that the four always add up to exactly
/// `max_round_duration`. Ten minutes give the defaults: 1, 2, 5 and
/// 2 minutes.
///
/// - `attack` has two tenths since Red observes the cluster before it
///   attacks: a few batches of observation calls, each followed by an
///   answer of its model, then the attack and maybe a correction. One
///   minute left Red time for one answer and no look at the cluster.
/// - The tenth comes from `recovering`, which only waits for the SLOs to
///   come back once the fault is lifted: the 30 s windows of the series to
///   empty, then 10 s of green. Two minutes are three times that; the
///   median time from the attack to the recovery was 59 s in the
///   tournament of 2026-12-08, the correct declaration included.
/// - `in_progress`, Blue's time, keeps its five tenths, which Blue's
///   prompt states.
#[must_use]
pub fn round_config(max_round_duration: Duration) -> RoundConfig {
    let total = max_round_duration;
    let tenth = total / 10;
    let open_timeout = tenth;
    let attack_timeout = tenth * 2;
    let in_progress_timeout = tenth * 5;
    let recovering_timeout = total
        .saturating_sub(open_timeout)
        .saturating_sub(attack_timeout)
        .saturating_sub(in_progress_timeout);

    RoundConfig {
        open_timeout,
        attack_timeout,
        in_progress_timeout,
        recovering_timeout,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{round_config, Settings, DIAGNOSIS_ATTEMPTS, TOOL_TIMEOUT};

    #[test]
    fn red_gets_two_minutes_to_observe_and_attack_in_a_default_round() {
        let config = round_config(Duration::from_secs(600));

        assert_eq!(config.attack_timeout, Duration::from_secs(120));
        assert_eq!(config.in_progress_timeout, Duration::from_secs(300));
        assert_eq!(config.recovering_timeout, Duration::from_secs(120));
    }
    use crate::round::RoundConfig;

    #[test]
    fn ten_minutes_split_into_the_default_timeouts() {
        assert_eq!(
            round_config(Duration::from_secs(600)),
            RoundConfig::default()
        );
    }

    #[test]
    fn the_four_timeouts_add_up_to_the_longest_round() {
        for millis in [1, 7, 999, 1_000, 61_234, 300_000, 600_001, 86_400_000] {
            let longest = Duration::from_millis(millis);

            let config = round_config(longest);

            assert_eq!(config.max_round_duration(), longest, "{millis} ms");
            assert!(config.in_progress_timeout >= config.open_timeout);
        }
    }

    #[test]
    fn five_minutes_are_split_in_the_same_proportions() {
        let config = round_config(Duration::from_secs(300));

        assert_eq!(config.open_timeout, Duration::from_secs(30));
        assert_eq!(config.attack_timeout, Duration::from_secs(60));
        assert_eq!(config.in_progress_timeout, Duration::from_secs(150));
        assert_eq!(config.recovering_timeout, Duration::from_secs(60));
    }

    #[test]
    fn the_roadmap_numbers() {
        let settings = Settings::default();

        assert_eq!(settings.slo_poll_interval, Duration::from_secs(2));
        assert_eq!(settings.green_period, Duration::from_secs(60));
        assert_eq!(settings.green_timeout, Duration::from_secs(180));
        assert_eq!(settings.red_call_budget, 12);
        assert_eq!(DIAGNOSIS_ATTEMPTS, 3);
    }

    #[test]
    fn a_held_request_ends_before_the_agent_gives_up_on_it() {
        // The agents' client waits 30 s for an answer on top of `wait_ms`.
        assert!(Settings::default().max_wait < Duration::from_secs(30));
    }

    #[test]
    fn a_tool_call_is_answered_before_the_agent_gives_up_on_it() {
        // The agents' client waits 30 s for an answer; one request to the
        // cluster may take 15 s and a query to Prometheus 12 s.
        assert!(TOOL_TIMEOUT < Duration::from_secs(30));
        assert!(TOOL_TIMEOUT > Duration::from_secs(15));
    }
}
