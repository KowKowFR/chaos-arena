//! Credits: what a matchup spent, what a full tournament would spend, and
//! where that leaves the monthly credits.
//!
//! Only the calls of players on the API credits count against the monthly
//! credits (`CreditBudget::used_micro_usd`); a `claude -p` session or a local
//! model costs no credits. The estimates of the referee follow the same
//! rule (`ModelCatalogue::estimate`).

use common::read_api::{
    Connection, CreditBudget, MatchupResults, ModelCatalogue, TournamentConfig, UsageBySide,
};
use common::Side;
use serde::{Deserialize, Serialize};

use crate::config::MatchupFile;
use crate::format::{duration_ms, thousands, usd};

/// The part of `usage` paid with the API credits: the cost of each side
/// whose player is a model on [`Connection::ApiCredits`].
#[must_use]
pub fn credits_micro_usd(config: &TournamentConfig, usage: &UsageBySide) -> u64 {
    Side::ALL
        .into_iter()
        .filter(|side| {
            config
                .ai(*side)
                .is_some_and(|player| player.connection == Connection::ApiCredits)
        })
        .map(|side| usage.side(side).cost_micro_usd)
        .fold(0, u64::saturating_add)
}

/// `value × target / played`, rounded down: what `target` rounds would take
/// at the pace of the `played` ones. `None` when no round was played.
#[must_use]
pub fn extrapolate(value: u64, played: u32, target: u32) -> Option<u64> {
    if played == 0 {
        return None;
    }
    let scaled = u128::from(value) * u128::from(target) / u128::from(played);
    Some(u64::try_from(scaled).unwrap_or(u64::MAX))
}

/// What a matchup measured, and what its full tournament would take at the
/// same pace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measured {
    /// Rounds that are finished.
    pub rounds: u32,
    /// Credits the matchup used.
    pub credits_micro_usd: u64,
    /// Tokens of both sides.
    pub tokens: u64,
    /// Rounds of the full tournament: the number of the configuration file.
    pub full_rounds: u32,
    /// Credits of the full tournament at the measured pace.
    pub full_credits_micro_usd: Option<u64>,
    /// Tokens of the full tournament at the measured pace.
    pub full_tokens: Option<u64>,
}

impl Measured {
    /// The measures of `matchup`, extrapolated to `full_rounds`.
    #[must_use]
    pub fn of(matchup: &MatchupResults, full_rounds: u32) -> Self {
        let rounds = matchup.rounds_finished;
        let credits = credits_micro_usd(&matchup.tournament.config, &matchup.usage);
        let tokens = matchup.usage.total.total_tokens;
        Self {
            rounds,
            credits_micro_usd: credits,
            tokens,
            full_rounds,
            full_credits_micro_usd: extrapolate(credits, rounds, full_rounds),
            full_tokens: extrapolate(tokens, rounds, full_rounds),
        }
    }

    /// One line for people: what was measured and, when the run was shorter
    /// than the file, what the full tournament would take.
    #[must_use]
    pub fn describe(&self) -> String {
        let measured = format!(
            "{} rounds measured: {} of credits, {} tokens",
            self.rounds,
            usd(self.credits_micro_usd),
            thousands(self.tokens)
        );
        if self.rounds == self.full_rounds {
            return measured;
        }
        match (self.full_credits_micro_usd, self.full_tokens) {
            (Some(credits), Some(tokens)) => format!(
                "{measured}; a full tournament of {} rounds at this pace: {} of credits, {} tokens",
                self.full_rounds,
                usd(credits),
                thousands(tokens)
            ),
            _ => format!("{measured}; no round finished, nothing to extrapolate"),
        }
    }
}

/// Sums values that may be unknown: unknown as soon as one is.
#[must_use]
pub fn sum_known(values: impl IntoIterator<Item = Option<u64>>) -> Option<u64> {
    values.into_iter().try_fold(0u64, |total, value| {
        value.map(|value| total.saturating_add(value))
    })
}

/// The estimate of the referee for one matchup, as a phrase: `about 2h 00m,
/// about $10.20 of credits`.
#[must_use]
pub fn estimate_phrase(catalogue: &ModelCatalogue, config: &TournamentConfig) -> String {
    let estimate = catalogue.estimate(config);
    let duration = estimate.duration_ms.map_or_else(
        || "no duration estimate".to_owned(),
        |ms| format!("about {}", duration_ms(ms)),
    );
    let credits = match estimate.credits_micro_usd {
        Some(0) => "no credits".to_owned(),
        Some(micro) => format!("about {} of credits", usd(micro)),
        None => "no credit estimate".to_owned(),
    };
    format!("{duration}, {credits}")
}

/// The estimates of the referee for a plan: the run as it will be played,
/// and the full tournaments of the files when the run is shorter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanEstimate {
    /// Duration of the run.
    pub duration_ms: Option<u64>,
    /// Credits of the run.
    pub credits_micro_usd: Option<u64>,
    /// Credits of the full tournaments, when the run is shorter than the
    /// files.
    pub full_credits_micro_usd: Option<Option<u64>>,
}

impl PlanEstimate {
    /// The estimates of `plan`.
    #[must_use]
    pub fn of<'a>(
        catalogue: &ModelCatalogue,
        plan: impl IntoIterator<Item = &'a MatchupFile>,
    ) -> Self {
        let plan: Vec<&MatchupFile> = plan.into_iter().collect();
        let estimates: Vec<_> = plan
            .iter()
            .map(|file| catalogue.estimate(&file.config))
            .collect();
        let shortened = plan.iter().any(|file| file.is_shortened());
        let full = plan.iter().map(|file| {
            let full = TournamentConfig {
                rounds: file.file_rounds,
                ..file.config.clone()
            };
            catalogue.estimate(&full).credits_micro_usd
        });

        Self {
            duration_ms: sum_known(estimates.iter().map(|estimate| estimate.duration_ms)),
            credits_micro_usd: sum_known(
                estimates.iter().map(|estimate| estimate.credits_micro_usd),
            ),
            full_credits_micro_usd: shortened.then(|| sum_known(full)),
        }
    }
}

/// What the monthly credits look like, and where `planned` more credits
/// would leave them. One line per fact.
#[must_use]
pub fn budget_lines(
    budget: &CreditBudget,
    planned: Option<u64>,
    planned_what: &str,
) -> Vec<String> {
    let used = budget.used_micro_usd;
    let mut lines = Vec::new();

    let Some(included) = budget.included_micro_usd else {
        lines.push(format!(
            "Credits this month: {} used; the referee does not know the credits included in the plan",
            usd(used)
        ));
        if let Some(planned) = planned {
            lines.push(format!(
                "{planned_what}: {}, which would bring the month to {}",
                usd(planned),
                usd(used.saturating_add(planned))
            ));
        }
        return lines;
    };

    let projected = budget
        .projected_micro_usd
        .map(|projected| format!(" (end of month at the current pace: {})", usd(projected)))
        .unwrap_or_default();
    lines.push(format!(
        "Credits this month: {} used of {} included{projected}",
        usd(used),
        usd(included)
    ));

    if let Some(planned) = planned {
        let after = used.saturating_add(planned);
        let verdict = if after <= included {
            format!("fits: {} would remain", usd(included - after))
        } else {
            format!(
                "does NOT fit: {} over the included credits",
                usd(after - included)
            )
        };
        lines.push(format!(
            "{planned_what}: {} -> {} of {} used, {verdict}",
            usd(planned),
            usd(after),
            usd(included)
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use common::read_api::{
        AiPlayer, BluePlayer, Connection, CreditBudget, MatchupResults, RedPlayer,
        TournamentConfig, UsageBySide,
    };

    use super::{
        budget_lines, credits_micro_usd, estimate_phrase, extrapolate, sum_known, Measured,
        PlanEstimate,
    };
    use crate::config::MatchupFile;
    use crate::testing::{
        ai_vs_ai, ai_vs_runbook, budget, catalogue, finished, matchup_over, random_vs_ai, totals,
        tournament_id,
    };

    fn usage(red_cost: u64, blue_cost: u64) -> UsageBySide {
        let red = totals(1, 100, 10, 0, red_cost);
        let blue = totals(2, 200, 20, 0, blue_cost);
        let mut total = red;
        total.merge(&blue);
        UsageBySide { red, blue, total }
    }

    fn file(config: TournamentConfig, file_rounds: u32) -> MatchupFile {
        MatchupFile {
            label: "m".to_owned(),
            path: "m.toml".into(),
            config,
            file_rounds,
        }
    }

    #[test]
    fn only_the_sides_on_the_api_credits_use_credits() {
        let session = AiPlayer {
            model: "claude-opus-5-5".to_owned(),
            connection: Connection::ClaudeCodeSession,
        };
        let on_session = TournamentConfig {
            blue: BluePlayer::Ai(session),
            ..ai_vs_ai()
        };

        assert_eq!(credits_micro_usd(&ai_vs_ai(), &usage(30, 70)), 100);
        assert_eq!(credits_micro_usd(&ai_vs_runbook(), &usage(30, 70)), 30);
        assert_eq!(credits_micro_usd(&random_vs_ai(), &usage(30, 70)), 70);
        assert_eq!(credits_micro_usd(&on_session, &usage(30, 70)), 30);
        let no_model = TournamentConfig::new(RedPlayer::Random { seed: None }, BluePlayer::Runbook);
        assert_eq!(credits_micro_usd(&no_model, &usage(30, 70)), 0);
    }

    #[test]
    fn extrapolation_scales_the_pace_and_rounds_down() {
        assert_eq!(extrapolate(300, 3, 20), Some(2_000));
        assert_eq!(extrapolate(100, 3, 20), Some(666));
        assert_eq!(extrapolate(100, 3, 3), Some(100));
        assert_eq!(extrapolate(100, 0, 20), None);
        assert_eq!(extrapolate(u64::MAX, 1, 20), Some(u64::MAX));
    }

    #[test]
    fn a_matchup_is_measured_and_extrapolated_to_its_file() {
        let id = tournament_id(1);
        let matchup: MatchupResults = matchup_over(finished(id, ai_vs_ai()));
        let credits = matchup.usage.red.cost_micro_usd + matchup.usage.blue.cost_micro_usd;
        let tokens = matchup.usage.total.total_tokens;

        let measured = Measured::of(&matchup, 20);

        assert_eq!(matchup.rounds_finished, 3);
        assert_eq!(
            measured,
            Measured {
                rounds: 3,
                credits_micro_usd: credits,
                tokens,
                full_rounds: 20,
                full_credits_micro_usd: Some(credits * 20 / 3),
                full_tokens: Some(tokens * 20 / 3),
            }
        );
        assert_eq!(
            measured.describe(),
            "3 rounds measured: $0.29 of credits, 44,040 tokens; a full tournament of 20 rounds \
             at this pace: $1.91 of credits, 293,600 tokens"
        );
        assert_eq!(
            Measured::of(&matchup, 3).describe(),
            "3 rounds measured: $0.29 of credits, 44,040 tokens"
        );
    }

    #[test]
    fn sums_are_unknown_when_a_part_is() {
        assert_eq!(sum_known([Some(1), Some(2)]), Some(3));
        assert_eq!(sum_known([Some(1), None]), None);
        assert_eq!(sum_known([]), Some(0));
    }

    #[test]
    fn the_estimates_of_the_referee_are_phrased_and_summed() {
        let catalogue = catalogue();
        let mut unknown = catalogue.clone();
        unknown.round_duration_estimate_ms = None;
        unknown.models[0].round_cost_as_blue_micro_usd = None;

        assert_eq!(
            estimate_phrase(&catalogue, &ai_vs_ai()),
            "about 2h 00m, about $10.20 of credits"
        );
        assert_eq!(
            estimate_phrase(
                &catalogue,
                &TournamentConfig::new(RedPlayer::Random { seed: None }, BluePlayer::Runbook)
            ),
            "about 2h 00m, no credits"
        );
        assert_eq!(
            estimate_phrase(&unknown, &ai_vs_ai()),
            "no duration estimate, no credit estimate"
        );

        let full = [file(ai_vs_ai(), 20), file(ai_vs_runbook(), 20)];
        assert_eq!(
            PlanEstimate::of(&catalogue, &full),
            PlanEstimate {
                duration_ms: Some(40 * 360_000),
                credits_micro_usd: Some(20 * (80_000 + 430_000) + 20 * 80_000),
                full_credits_micro_usd: None,
            }
        );

        let short = [file(
            TournamentConfig {
                rounds: 3,
                ..ai_vs_ai()
            },
            20,
        )];
        assert_eq!(
            PlanEstimate::of(&catalogue, &short),
            PlanEstimate {
                duration_ms: Some(3 * 360_000),
                credits_micro_usd: Some(3 * 510_000),
                full_credits_micro_usd: Some(Some(20 * 510_000)),
            }
        );
    }

    #[test]
    fn the_budget_says_whether_the_plan_fits() {
        assert_eq!(
            budget_lines(&budget(90_000_000), Some(5_000_000), "This run (estimate)"),
            [
                "Credits this month: $90.00 used of $100.00 included",
                "This run (estimate): $5.00 -> $95.00 of $100.00 used, fits: $5.00 would remain",
            ]
        );
        assert_eq!(
            budget_lines(
                &budget(90_000_000),
                Some(12_500_000),
                "Full run (extrapolated)"
            )[1],
            "Full run (extrapolated): $12.50 -> $102.50 of $100.00 used, does NOT fit: $2.50 over \
             the included credits"
        );

        let projected = CreditBudget {
            projected_micro_usd: Some(140_000_000),
            ..budget(30_000_000)
        };
        assert_eq!(
            budget_lines(&projected, None, "unused"),
            ["Credits this month: $30.00 used of $100.00 included (end of month at the current pace: $140.00)"]
        );

        let unknown = CreditBudget {
            included_micro_usd: None,
            ..budget(30_000_000)
        };
        assert_eq!(
            budget_lines(&unknown, Some(1_000_000), "This run (estimate)"),
            [
                "Credits this month: $30.00 used; the referee does not know the credits included in the plan",
                "This run (estimate): $1.00, which would bring the month to $31.00",
            ]
        );
    }
}
