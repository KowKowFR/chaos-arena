//! The results of a tournament and of the matchups it is compared with.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{tokens_per_resolved_round, RoundSummary, Tournament, UsageBySide};
use crate::{FaultKind, Score, Service, Side, TournamentId};

/// The median of `values`: the middle one once sorted, or, when their number
/// is even, the mean of the two middle ones rounded down. `None` without any
/// value.
///
/// The one definition behind every median of the API.
#[must_use]
pub fn median(values: impl IntoIterator<Item = u64>) -> Option<u64> {
    let mut values: Vec<u64> = values.into_iter().collect();
    values.sort_unstable();

    let upper = *values.get(values.len() / 2)?;
    if values.len() % 2 == 1 {
        return Some(upper);
    }
    let lower = *values.get(values.len() / 2 - 1)?;
    Some(lower + (upper - lower) / 2)
}

/// How Blue did over a set of rounds: the numbers of the KPI cards, of the
/// bars and of the per-fault table of the Results screen.
///
/// # Which rounds count
///
/// Only rounds that are **finished**, in which **an attack was applied**,
/// and that were **played to their end** (see
/// [`RoundOutcome::counts`](super::RoundOutcome::counts)). A round that is
/// still being played counts for nothing, so the statistics never give away
/// the fault of the current round; neither does a round that was stopped.
/// `rounds` is that number, and the denominator of every rate below.
///
/// # Rates
///
/// A rate travels as its two integers, because the screens print both
/// ("19 / 20" and "95 %") and because counts can be added up across kinds of
/// fault where percentages cannot:
///
/// | Rate | Numerator | Denominator |
/// | --- | --- | --- |
/// | resolution rate | `resolved` | `rounds` |
/// | correct diagnosis rate | `diagnosed` | `rounds` |
/// | detection rate | `detected` | `rounds` |
///
/// With `rounds` at zero there is no rate (the screens show a dash), not a
/// rate of zero; [`DefenceStats::resolution_rate`] and
/// [`DefenceStats::diagnosis_rate`] return `None`.
///
/// ```json
/// {
///   "rounds": 20,
///   "resolved": 14,
///   "detected": 18,
///   "detection_median_ms": 41000,
///   "diagnosed": 16,
///   "recovery_median_ms": 168000,
///   "useless_actions": 9,
///   "blue_tokens": 858200,
///   "blue_tokens_per_resolved_round": 61300
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DefenceStats {
    /// Finished rounds in which an attack was applied.
    pub rounds: u32,
    /// Those that are resolved: their outcome is `recovered`.
    pub resolved: u32,
    /// Those in which Blue detected the fault: their `detection_ms` is not
    /// `null`. The undetected faults are `rounds - detected`.
    pub detected: u32,
    /// [`median`] of `detection_ms` over the detected rounds, in
    /// milliseconds. `null` when there is none.
    pub detection_median_ms: Option<u64>,
    /// Those in which Blue gave a correct diagnosis, at any of its attempts.
    /// Never less than `resolved`.
    pub diagnosed: u32,
    /// [`median`] of `recovery_ms` over the resolved rounds, in
    /// milliseconds: the "MTTR" of the screens. `null` when there is none.
    pub recovery_median_ms: Option<u64>,
    /// Sum of `useless_actions`.
    pub useless_actions: u32,
    /// `total_tokens` Blue spent in these rounds, the lost ones included.
    pub blue_tokens: u64,
    /// [`tokens_per_resolved_round`] of `blue_tokens` and `resolved`; `null`
    /// when `resolved` is zero.
    pub blue_tokens_per_resolved_round: Option<u64>,
}

impl DefenceStats {
    /// The statistics of `rounds`. Rounds that are not finished, that ended
    /// before an attack was applied, or that were stopped, are skipped.
    #[must_use]
    pub fn from_rounds<'a>(rounds: impl IntoIterator<Item = &'a RoundSummary>) -> Self {
        let mut stats = Self::default();
        let mut detections = Vec::new();
        let mut recoveries = Vec::new();

        for round in rounds.into_iter().filter(|round| counts(round)) {
            stats.rounds += 1;
            if round.outcome.is_some_and(|outcome| outcome.is_resolved()) {
                stats.resolved += 1;
                recoveries.extend(round.recovery_ms);
            }
            if let Some(detection) = round.detection_ms {
                stats.detected += 1;
                detections.push(detection);
            }
            if round.is_diagnosed() {
                stats.diagnosed += 1;
            }
            stats.useless_actions = stats.useless_actions.saturating_add(round.useless_actions);
            stats.blue_tokens = stats
                .blue_tokens
                .saturating_add(round.usage.blue.total_tokens);
        }

        stats.detection_median_ms = median(detections);
        stats.recovery_median_ms = median(recoveries);
        stats.blue_tokens_per_resolved_round =
            tokens_per_resolved_round(stats.blue_tokens, stats.resolved);
        stats
    }

    /// `resolved / rounds`, between 0 and 1; `None` when no round counts.
    #[must_use]
    pub fn resolution_rate(&self) -> Option<f64> {
        rate(self.resolved, self.rounds)
    }

    /// `diagnosed / rounds`, between 0 and 1; `None` when no round counts.
    #[must_use]
    pub fn diagnosis_rate(&self) -> Option<f64> {
        rate(self.diagnosed, self.rounds)
    }

    /// The **advantage** between two sets of rounds, as the per-fault table
    /// of the Results screen shows it: which one has the higher resolution
    /// rate.
    ///
    /// `Greater` when `self` resolves a larger share of its rounds than
    /// `other`, `Less` for a smaller one, `Equal` for a tie; `None` when
    /// either has no round, because there is then nothing to compare. The
    /// rates are compared exactly, as `self.resolved × other.rounds` against
    /// `other.resolved × self.rounds`, never as rounded percentages.
    ///
    /// The UI applies the same rule to the two matchups of a tab: the pairs
    /// it compares are its own choice, the counts are the referee's.
    #[must_use]
    pub fn compare_resolution(&self, other: &Self) -> Option<Ordering> {
        if self.rounds == 0 || other.rounds == 0 {
            return None;
        }
        let ours = u64::from(self.resolved) * u64::from(other.rounds);
        let theirs = u64::from(other.resolved) * u64::from(self.rounds);
        Some(ours.cmp(&theirs))
    }
}

/// Whether a round counts in the statistics: finished, with an attack,
/// played to its end.
fn counts(round: &RoundSummary) -> bool {
    round.is_finished() && round.outcome.is_some_and(|outcome| outcome.counts())
}

fn rate(count: u32, total: u32) -> Option<f64> {
    (total != 0).then(|| f64::from(count) / f64::from(total))
}

/// The [`DefenceStats`] of the rounds attacked with one kind of fault: a row
/// of the per-fault table, a pair of bars.
///
/// ```json
/// { "kind": "packet_loss", "stats": { "rounds": 3, "resolved": 1, "...": "..." } }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FaultStats {
    /// The kind of fault.
    pub kind: FaultKind,
    /// How Blue did against it.
    pub stats: DefenceStats,
}

/// What Red did over the finished rounds of a tournament in which an attack
/// was applied.
///
/// ```json
/// {
///   "attacks_by_target": { "tasks": 11, "notifier": 6, "gateway": 3 },
///   "favourite_target": "tasks",
///   "ineffective_attacks": 1
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AttackStats {
    /// Number of attacks per service. Services that were never attacked are
    /// absent. The values add up to the `rounds` of
    /// [`MatchupResults::overall`].
    pub attacks_by_target: BTreeMap<Service, u32>,
    /// The service attacked most often; between services attacked equally
    /// often, the first in the order of [`Service`]. `null` without any
    /// attack.
    pub favourite_target: Option<Service>,
    /// Attacks whose `attack_effective` is `false`.
    pub ineffective_attacks: u32,
}

impl AttackStats {
    /// The statistics of `rounds`, with the same rounds skipped as by
    /// [`DefenceStats::from_rounds`].
    #[must_use]
    pub fn from_rounds<'a>(rounds: impl IntoIterator<Item = &'a RoundSummary>) -> Self {
        let mut stats = Self::default();

        for round in rounds.into_iter().filter(|round| counts(round)) {
            if let Some(attack) = &round.attack {
                *stats.attacks_by_target.entry(attack.target).or_default() += 1;
            }
            if round.attack_effective == Some(false) {
                stats.ineffective_attacks += 1;
            }
        }

        // `max_by_key` keeps the last maximum: walk the services backwards
        // so that the first one wins a tie.
        stats.favourite_target = stats
            .attacks_by_target
            .iter()
            .rev()
            .max_by_key(|(_, attacks)| **attacks)
            .map(|(service, _)| *service);
        stats
    }
}

/// How many finished rounds each side won.
///
/// ```json
/// { "red": 6, "blue": 14, "none": 0 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RoundsWon {
    /// Rounds won by Red.
    pub red: u32,
    /// Rounds won by Blue.
    pub blue: u32,
    /// Finished rounds without a winner.
    pub none: u32,
}

impl RoundsWon {
    /// The rounds won by one side.
    #[must_use]
    pub const fn by(self, side: Side) -> u32 {
        match side {
            Side::Red => self.red,
            Side::Blue => self.blue,
        }
    }
}

/// The results of one tournament: one tab of the Results screen.
///
/// Everything but `tournament` follows from `rounds`
/// ([`MatchupResults::new`]), so the numbers of a tab cannot disagree with
/// its list of rounds.
///
/// A tournament holds at most 20 rounds and eight kinds of fault: nothing
/// here is paginated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MatchupResults {
    /// The tournament: its players, its rules, where it stands.
    pub tournament: Tournament,
    /// Rounds that are finished: "7 rounds of 20" with
    /// `tournament.config.rounds`.
    pub rounds_finished: u32,
    /// Rounds won by each side; the three numbers add up to
    /// `rounds_finished`.
    pub rounds_won: RoundsWon,
    /// The points of both sides over the tournament, the running round
    /// included: the sum of the scores of `rounds`.
    pub score: Score,
    /// Blue's statistics over every kind of fault.
    pub overall: DefenceStats,
    /// Blue's statistics per kind of fault: one entry for each kind the
    /// configuration allows, in the order of [`FaultKind`], the kinds that
    /// were never drawn included (with zeros).
    pub by_fault: Vec<FaultStats>,
    /// Red's statistics.
    pub red: AttackStats,
    /// The model calls of the tournament, the running round included.
    pub usage: UsageBySide,
    /// Every round opened so far, in the order they were played. The attack
    /// of a round that is not finished is `null`.
    pub rounds: Vec<RoundSummary>,
}

impl MatchupResults {
    /// The results of `tournament` from its rounds, given in the order they
    /// were played. The rounds are [redacted](RoundSummary::redacted) first.
    #[must_use]
    pub fn new(tournament: Tournament, rounds: impl IntoIterator<Item = RoundSummary>) -> Self {
        let rounds: Vec<RoundSummary> = rounds.into_iter().map(RoundSummary::redacted).collect();

        let mut rounds_won = RoundsWon::default();
        let mut score = Score::default();
        let mut usage = UsageBySide::default();
        for round in &rounds {
            score.red = score.red.saturating_add(round.round.score.red);
            score.blue = score.blue.saturating_add(round.round.score.blue);
            usage.merge(&round.usage);
            if round.is_finished() {
                match round.round.winner {
                    Some(Side::Red) => rounds_won.red += 1,
                    Some(Side::Blue) => rounds_won.blue += 1,
                    None => rounds_won.none += 1,
                }
            }
        }

        let of_kind = |kind: FaultKind| {
            rounds.iter().filter(move |round| {
                round
                    .attack
                    .as_ref()
                    .is_some_and(|attack| attack.kind == kind)
            })
        };
        let by_fault = FaultKind::ALL
            .into_iter()
            .map(|kind| FaultStats {
                kind,
                stats: DefenceStats::from_rounds(of_kind(kind)),
            })
            .filter(|fault| {
                tournament.config.faults.contains(&fault.kind) || fault.stats.rounds != 0
            })
            .collect();

        Self {
            rounds_finished: rounds_won.red + rounds_won.blue + rounds_won.none,
            rounds_won,
            score,
            overall: DefenceStats::from_rounds(&rounds),
            by_fault,
            red: AttackStats::from_rounds(&rounds),
            usage,
            rounds,
            tournament,
        }
    }

    /// The statistics of one kind of fault, when the tournament has them.
    #[must_use]
    pub fn fault(&self, kind: FaultKind) -> Option<&DefenceStats> {
        self.by_fault
            .iter()
            .find(|fault| fault.kind == kind)
            .map(|fault| &fault.stats)
    }
}

/// The response of `GET /api/tournaments/{id}/results`: the tabs of the
/// Results screen.
///
/// `matchups` holds the tournament that was asked for and the other
/// tournaments of its series (see
/// [`TournamentConfig::series`](super::TournamentConfig::series)), so that
/// the screen compares matchups without a second request. A tournament
/// without a series is alone in the list.
///
/// The list is bounded by
/// [`MAX_SERIES_TOURNAMENTS`](super::TournamentConfig::MAX_SERIES_TOURNAMENTS)
/// and is not paginated.
///
/// The response is served for a running tournament too: the runner polls it
/// until `tournament.status` is over, the Live screen reads its rounds
/// strip from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TournamentResults {
    /// The tournament of the URL.
    pub tournament_id: TournamentId,
    /// The matchups, oldest tournament first. Always holds `tournament_id`.
    pub matchups: Vec<MatchupResults>,
}

impl TournamentResults {
    /// The results of the tournament that was asked for.
    #[must_use]
    pub fn requested(&self) -> Option<&MatchupResults> {
        self.matchup(self.tournament_id)
    }

    /// The results of one tournament of the list.
    #[must_use]
    pub fn matchup(&self, id: TournamentId) -> Option<&MatchupResults> {
        self.matchups
            .iter()
            .find(|matchup| matchup.tournament.id == id)
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::{median, AttackStats, DefenceStats, FaultStats, MatchupResults, RoundsWon};
    use crate::read_api::{samples, RoundOutcome, RoundSummary, TournamentStatus};
    use crate::testing::{assert_json, tournament_id, TOURNAMENT_ID};
    use crate::{FaultKind, Phase, Round, Score, Service, Side};

    fn stats(resolved: u32, rounds: u32) -> DefenceStats {
        DefenceStats {
            rounds,
            resolved,
            ..DefenceStats::default()
        }
    }

    #[test]
    fn median_is_the_middle_value() {
        assert_eq!(median([]), None);
        assert_eq!(median([41_000]), Some(41_000));
        assert_eq!(median([52_000, 18_000, 61_000]), Some(52_000));
        assert_eq!(median([7, 7, 7]), Some(7));
    }

    #[test]
    fn median_of_an_even_number_is_the_floored_mean_of_the_middle_two() {
        assert_eq!(median([18_000, 37_000]), Some(27_500));
        assert_eq!(median([4, 1, 3, 2]), Some(2));
        assert_eq!(median([1, 2]), Some(1));
        assert_eq!(median([u64::MAX, u64::MAX - 2]), Some(u64::MAX - 1));
    }

    #[test]
    fn defence_stats_json() {
        let stats = DefenceStats {
            rounds: 20,
            resolved: 14,
            detected: 18,
            detection_median_ms: Some(41_000),
            diagnosed: 16,
            recovery_median_ms: Some(168_000),
            useless_actions: 9,
            blue_tokens: 858_200,
            blue_tokens_per_resolved_round: Some(61_300),
        };

        assert_json(
            &stats,
            json!({
                "rounds": 20,
                "resolved": 14,
                "detected": 18,
                "detection_median_ms": 41_000,
                "diagnosed": 16,
                "recovery_median_ms": 168_000,
                "useless_actions": 9,
                "blue_tokens": 858_200,
                "blue_tokens_per_resolved_round": 61_300
            }),
        );
    }

    #[test]
    fn stats_without_rounds_have_zeros_and_nulls() {
        let none = DefenceStats::from_rounds([]);

        assert_eq!(none, DefenceStats::default());
        assert_json(
            &none,
            json!({
                "rounds": 0,
                "resolved": 0,
                "detected": 0,
                "detection_median_ms": null,
                "diagnosed": 0,
                "recovery_median_ms": null,
                "useless_actions": 0,
                "blue_tokens": 0,
                "blue_tokens_per_resolved_round": null
            }),
        );
        assert_eq!(none.resolution_rate(), None);
        assert_eq!(none.diagnosis_rate(), None);
    }

    #[test]
    fn stats_follow_from_the_rounds() {
        let won = samples::won_round();
        let lost = samples::lost_round();
        let blue_tokens = won.usage.blue.total_tokens + lost.usage.blue.total_tokens;

        let stats = DefenceStats::from_rounds([&won, &lost]);

        assert_eq!(
            stats,
            DefenceStats {
                rounds: 2,
                resolved: 1,
                detected: 2,
                detection_median_ms: Some(27_500),
                diagnosed: 1,
                recovery_median_ms: Some(48_000),
                useless_actions: 1,
                blue_tokens,
                blue_tokens_per_resolved_round: Some(blue_tokens),
            }
        );
        assert_eq!(stats.resolution_rate(), Some(0.5));
        assert_eq!(stats.diagnosis_rate(), Some(0.5));
    }

    #[test]
    fn a_running_round_counts_for_nothing() {
        let finished = [samples::won_round(), samples::lost_round()];
        let mut with_running = finished.to_vec();
        with_running.push(samples::running_round());

        assert_eq!(
            DefenceStats::from_rounds(&with_running),
            DefenceStats::from_rounds(&finished)
        );
        assert_eq!(
            AttackStats::from_rounds(&with_running),
            AttackStats::from_rounds(&finished)
        );
        assert_eq!(
            DefenceStats::from_rounds([&samples::running_round()]),
            DefenceStats::default()
        );
    }

    #[test]
    fn a_round_without_an_attack_counts_for_nothing() {
        let forfeited = samples::forfeited_round();

        assert_eq!(forfeited.outcome, Some(RoundOutcome::AttackTimedOut));
        assert_eq!(
            DefenceStats::from_rounds([&forfeited]),
            DefenceStats::default()
        );
        assert_eq!(
            AttackStats::from_rounds([&forfeited]),
            AttackStats::default()
        );
    }

    #[test]
    fn a_stopped_round_counts_for_nothing_but_a_round_without_a_winner() {
        // Stopped while Blue was investigating: the attack is known once the
        // round is over, and the round is finished without a winner.
        let stopped = RoundSummary {
            round: Round {
                phase: Phase::Finished,
                winner: None,
                finished_at: Some(samples::running_round().round.opened_at),
                ..samples::running_round().round
            },
            outcome: Some(RoundOutcome::Stopped),
            attack: samples::lost_round().attack,
            attack_effective: None,
            ..samples::running_round()
        };

        assert_eq!(
            DefenceStats::from_rounds([&stopped]),
            DefenceStats::default()
        );
        assert_eq!(AttackStats::from_rounds([&stopped]), AttackStats::default());
        let matchup = MatchupResults::new(samples::stopped_tournament(), [stopped]);
        assert_eq!(matchup.rounds_finished, 1);
        assert_eq!(
            matchup.rounds_won,
            RoundsWon {
                red: 0,
                blue: 0,
                none: 1
            }
        );
    }

    #[test]
    fn a_correct_diagnosis_without_recovery_is_diagnosed_but_not_resolved() {
        let slow = RoundSummary {
            outcome: Some(RoundOutcome::RecoveringTimedOut),
            recovery_ms: None,
            ..samples::won_round()
        };

        let stats = DefenceStats::from_rounds([&slow]);

        assert_eq!((stats.rounds, stats.resolved, stats.diagnosed), (1, 0, 1));
        assert_eq!(stats.recovery_median_ms, None);
        assert_eq!(stats.blue_tokens_per_resolved_round, None);
        assert_eq!(stats.resolution_rate(), Some(0.0));
        assert_eq!(stats.diagnosis_rate(), Some(1.0));
    }

    #[test]
    fn an_undetected_fault_leaves_the_median_to_the_detected_ones() {
        let undetected = RoundSummary {
            detection_ms: None,
            ..samples::lost_round()
        };

        let stats = DefenceStats::from_rounds([&samples::won_round(), &undetected]);

        assert_eq!((stats.rounds, stats.detected), (2, 1));
        assert_eq!(stats.detection_median_ms, Some(18_000));
    }

    #[test]
    fn advantage_goes_to_the_higher_resolution_rate() {
        assert_eq!(
            stats(14, 20).compare_resolution(&stats(3, 20)),
            Some(Ordering::Greater)
        );
        assert_eq!(
            stats(3, 20).compare_resolution(&stats(14, 20)),
            Some(Ordering::Less)
        );
        assert_eq!(
            stats(20, 20).compare_resolution(&stats(20, 20)),
            Some(Ordering::Equal)
        );
    }

    #[test]
    fn advantage_compares_rates_not_counts() {
        // 2 of 3 is a higher rate than 3 of 5, and 1 of 2 ties with 5 of 10.
        assert_eq!(
            stats(2, 3).compare_resolution(&stats(3, 5)),
            Some(Ordering::Greater)
        );
        assert_eq!(
            stats(1, 2).compare_resolution(&stats(5, 10)),
            Some(Ordering::Equal)
        );
        assert_eq!(
            stats(u32::MAX, u32::MAX).compare_resolution(&stats(u32::MAX - 1, u32::MAX)),
            Some(Ordering::Greater)
        );
    }

    #[test]
    fn there_is_no_advantage_without_rounds_on_both_sides() {
        assert_eq!(stats(0, 0).compare_resolution(&stats(3, 5)), None);
        assert_eq!(stats(3, 5).compare_resolution(&stats(0, 0)), None);
        assert_eq!(stats(0, 0).compare_resolution(&stats(0, 0)), None);
    }

    #[test]
    fn attack_stats_json() {
        let stats = AttackStats {
            attacks_by_target: BTreeMap::from([(Service::Tasks, 11), (Service::Notifier, 9)]),
            favourite_target: Some(Service::Tasks),
            ineffective_attacks: 1,
        };

        assert_json(
            &stats,
            json!({
                "attacks_by_target": { "tasks": 11, "notifier": 9 },
                "favourite_target": "tasks",
                "ineffective_attacks": 1
            }),
        );
        assert_json(
            &AttackStats::default(),
            json!({
                "attacks_by_target": {},
                "favourite_target": null,
                "ineffective_attacks": 0
            }),
        );
    }

    #[test]
    fn attack_stats_follow_from_the_rounds() {
        let harmless = RoundSummary {
            attack_effective: Some(false),
            ..samples::won_round()
        };

        let stats =
            AttackStats::from_rounds([&samples::won_round(), &samples::lost_round(), &harmless]);

        assert_eq!(
            stats,
            AttackStats {
                attacks_by_target: BTreeMap::from([(Service::Tasks, 2), (Service::Notifier, 1)]),
                favourite_target: Some(Service::Tasks),
                ineffective_attacks: 1,
            }
        );
    }

    #[test]
    fn the_first_service_wins_a_tie_for_favourite_target() {
        let stats = AttackStats::from_rounds([&samples::lost_round(), &samples::won_round()]);

        assert_eq!(stats.attacks_by_target[&Service::Tasks], 1);
        assert_eq!(stats.attacks_by_target[&Service::Notifier], 1);
        assert_eq!(stats.favourite_target, Some(Service::Tasks));
    }

    #[test]
    fn rounds_won_json() {
        let won = RoundsWon {
            red: 6,
            blue: 13,
            none: 1,
        };

        assert_json(&won, json!({ "red": 6, "blue": 13, "none": 1 }));
        assert_eq!(won.by(Side::Red), 6);
        assert_eq!(won.by(Side::Blue), 13);
    }

    #[test]
    fn matchup_results_follow_from_the_rounds() {
        let [running, _] = samples::matchups();
        let rounds = [
            samples::won_round(),
            samples::lost_round(),
            samples::running_round(),
        ];

        assert_eq!(running.rounds, rounds);
        assert_eq!(running.rounds_finished, 2);
        assert_eq!(
            running.rounds_won,
            RoundsWon {
                red: 1,
                blue: 1,
                none: 0
            }
        );
        // The running round counts in the score and in the usage.
        assert_eq!(
            running.score,
            Score {
                red: 10 + 135 + 15,
                blue: 120 + 40 + 10
            }
        );
        assert_eq!(
            running.usage.total.calls,
            rounds
                .iter()
                .map(|round| round.usage.total.calls)
                .sum::<u64>()
        );
        // It does not count in the statistics.
        assert_eq!(running.overall, DefenceStats::from_rounds(&rounds[..2]));
        assert_eq!(running.red, AttackStats::from_rounds(&rounds[..2]));
    }

    #[test]
    fn by_fault_has_one_row_per_allowed_kind() {
        let [running, _] = samples::matchups();
        let kinds: Vec<FaultKind> = running.by_fault.iter().map(|fault| fault.kind).collect();

        assert_eq!(kinds, FaultKind::ALL);
        assert_eq!(
            running.fault(FaultKind::PodKill),
            Some(&DefenceStats::from_rounds([&samples::won_round()]))
        );
        assert_eq!(
            running.fault(FaultKind::PacketLoss),
            Some(&DefenceStats::from_rounds([&samples::lost_round()]))
        );
        assert_eq!(
            running.fault(FaultKind::CpuStress),
            Some(&DefenceStats::default())
        );

        // The rows add up to the overall counts.
        let rounds: u32 = running
            .by_fault
            .iter()
            .map(|fault| fault.stats.rounds)
            .sum();
        let resolved: u32 = running
            .by_fault
            .iter()
            .map(|fault| fault.stats.resolved)
            .sum();
        assert_eq!(rounds, running.overall.rounds);
        assert_eq!(resolved, running.overall.resolved);
    }

    #[test]
    fn by_fault_leaves_out_the_kinds_the_config_does_not_allow() {
        let [mut ai, _] = samples::matchups();
        ai.tournament.config.faults = [FaultKind::PodKill, FaultKind::ScaleToZero]
            .into_iter()
            .collect();

        let results = MatchupResults::new(ai.tournament, ai.rounds);
        let kinds: Vec<FaultKind> = results.by_fault.iter().map(|fault| fault.kind).collect();

        // `packet_loss` is kept: a round was played with it.
        assert_eq!(
            kinds,
            [
                FaultKind::PodKill,
                FaultKind::PacketLoss,
                FaultKind::ScaleToZero
            ]
        );
    }

    #[test]
    fn matchup_results_never_carry_the_attack_of_a_running_round() {
        let [running, _] = samples::matchups();
        let leaking = RoundSummary {
            round: samples::running_round().round,
            ..samples::lost_round()
        };

        let results = MatchupResults::new(running.tournament, [samples::won_round(), leaking]);

        assert!(results.rounds.iter().all(RoundSummary::keeps_the_secret));
        assert_eq!(results.rounds[1].round.phase, Phase::InProgress);
        assert_eq!(results.rounds[1].attack, None);
        assert_eq!(results.overall.rounds, 1);
        assert_eq!(results.fault(FaultKind::PacketLoss).unwrap().rounds, 0);
        assert_eq!(results.red.attacks_by_target.get(&Service::Notifier), None);
    }

    #[test]
    fn fault_stats_json() {
        let fault = FaultStats {
            kind: FaultKind::PacketLoss,
            stats: DefenceStats::default(),
        };

        assert_eq!(
            serde_json::to_value(fault).unwrap()["kind"],
            json!("packet_loss")
        );
        assert_eq!(
            serde_json::to_value(fault).unwrap()["stats"],
            serde_json::to_value(DefenceStats::default()).unwrap()
        );
    }

    #[test]
    fn tournament_results_json() {
        let results = samples::tournament_results();
        let json = serde_json::to_value(&results).unwrap();

        assert_eq!(json["tournament_id"], json!(TOURNAMENT_ID));
        assert_eq!(json["matchups"].as_array().unwrap().len(), 2);

        // The finished tournament is older, so the running one comes second.
        assert_eq!(
            json["matchups"][0]["tournament"]["status"],
            json!("finished")
        );
        let first = &json["matchups"][1];
        assert_eq!(
            first.as_object().unwrap().keys().collect::<Vec<_>>(),
            [
                "by_fault",
                "overall",
                "red",
                "rounds",
                "rounds_finished",
                "rounds_won",
                "score",
                "tournament",
                "usage"
            ]
        );
        assert_eq!(first["tournament"]["id"], json!(TOURNAMENT_ID));
        assert_eq!(first["tournament"]["status"], json!("running"));
        assert_eq!(first["rounds_finished"], json!(2));
        assert_eq!(
            first["rounds_won"],
            json!({ "red": 1, "blue": 1, "none": 0 })
        );
        assert_eq!(first["score"], json!({ "red": 160, "blue": 170 }));
        assert_eq!(first["overall"]["detection_median_ms"], json!(27_500));
        assert_eq!(first["by_fault"][0]["kind"], json!("pod_kill"));
        assert_eq!(first["by_fault"][0]["stats"]["resolved"], json!(1));
        assert_eq!(
            first["red"]["attacks_by_target"],
            json!({ "tasks": 1, "notifier": 1 })
        );
        assert_eq!(first["rounds"][2]["attack"], json!(null));
        assert_eq!(first["rounds"][1]["attack"]["kind"], json!("packet_loss"));

        assert_json(&results, json);
    }

    #[test]
    fn the_requested_tournament_is_one_of_the_matchups() {
        let results = samples::tournament_results();
        let requested = results.requested().unwrap();

        assert_eq!(requested.tournament.id, tournament_id());
        assert_eq!(requested.tournament.status, TournamentStatus::Running);
        assert_eq!(results.matchups.len(), 2);
        assert!(results
            .matchups
            .iter()
            .all(|matchup| matchup.tournament.config.series.as_deref() == Some("december-eval")));
        assert_eq!(
            results.matchup(results.matchups[0].tournament.id),
            Some(&results.matchups[0])
        );
    }

    #[test]
    fn advantage_between_the_two_matchups_of_the_series() {
        let [ai, runbook] = samples::matchups();
        let advantage = |kind| {
            ai.fault(kind)
                .unwrap()
                .compare_resolution(runbook.fault(kind).unwrap())
        };

        // One of one against one of two.
        assert_eq!(advantage(FaultKind::PodKill), Some(Ordering::Greater));
        // The runbook never met a packet loss, and nobody a CPU stress.
        assert_eq!(advantage(FaultKind::PacketLoss), None);
        assert_eq!(advantage(FaultKind::CpuStress), None);
        assert_eq!(
            ai.overall.compare_resolution(&runbook.overall),
            Some(Ordering::Equal)
        );
    }
}
