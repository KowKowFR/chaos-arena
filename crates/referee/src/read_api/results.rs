//! The results of `GET /api/tournaments/{id}/results`.
//!
//! The answer holds the tournament of the URL and the other tournaments of
//! its series, oldest first; a tournament without a series is alone. Each
//! is a [`MatchupResults`] built by the contract from the summaries of its
//! rounds ([`MatchupResults::new`]): every number of a tab follows from its
//! rounds, the statistics count finished rounds only, and the rounds are
//! redacted again on the way. A series holds at most eight tournaments,
//! enforced when a tournament is created.
//!
//! A finished round carries the facts the scoring stored with its end; the
//! round being played its live facts (see the module of the read API).

use common::read_api::{MatchupResults, Tournament, TournamentResults};
use common::TournamentId;
use sqlx::PgPool;

use super::rounds::RoundRecord;
use super::{records, snapshot, ReadError};
use crate::db::read_api::{self as queries, RoundScope};
use crate::db::{tournaments, DbError};

/// The results of one tournament from the records of its rounds, in the
/// order they were played.
#[must_use]
pub fn matchup(tournament: Tournament, rounds: &[RoundRecord]) -> MatchupResults {
    MatchupResults::new(tournament, rounds.iter().map(RoundRecord::summary))
}

/// Reads the tournament `id` and the other tournaments of its series in one
/// snapshot, and computes their results.
///
/// # Errors
///
/// [`ReadError::TournamentNotFound`] when `id` names nothing,
/// [`ReadError::Db`] when the record cannot be read.
pub async fn results(db: &PgPool, id: TournamentId) -> Result<TournamentResults, ReadError> {
    let mut tx = snapshot(db).await?;

    let requested = tournaments::find(&mut *tx, id)
        .await?
        .ok_or(ReadError::TournamentNotFound(id))?;
    let ids = match &requested.config.series {
        Some(series) => queries::series_tournaments(&mut *tx, series).await?,
        None => vec![id],
    };

    let mut matchups = Vec::with_capacity(ids.len());
    for matchup_id in ids {
        let tournament = if matchup_id == id {
            requested.clone()
        } else {
            match tournaments::find(&mut *tx, matchup_id).await? {
                Some(tournament) => tournament,
                None => continue,
            }
        };
        let (rounds, _) = records(&mut tx, RoundScope::Tournament(matchup_id)).await?;
        matchups.push(matchup(tournament, &rounds));
    }

    tx.commit().await.map_err(DbError::from)?;
    Ok(TournamentResults {
        tournament_id: id,
        matchups,
    })
}

#[cfg(test)]
mod tests {
    use common::read_api::RoundOutcome;
    use common::{DiagnosisOutcome, Phase, Side};

    use super::matchup;
    use crate::read_api::rounds::tests::{attacked, graded, round};
    use crate::read_api::rounds::{RoundRecord, ScoringFacts};
    use crate::read_api::usage::tests::tournament;

    #[test]
    fn a_matchup_counts_its_finished_rounds_and_hides_the_attack_of_the_others() {
        let won = RoundRecord {
            scoring: ScoringFacts {
                detection_ms: Some(20_000),
                attack_effective: Some(true),
                useless_actions: 1,
            },
            ..attacked(Side::Blue, vec![graded(1, DiagnosisOutcome::Correct)])
        };
        let mut running = attacked(Side::Red, vec![graded(1, DiagnosisOutcome::Partial)]);
        running.round = round(2, Phase::InProgress, None);
        running.scoring.detection_ms = Some(5000);

        let results = matchup(tournament(), &[won, running]);

        assert_eq!(results.rounds_finished, 1);
        assert_eq!(results.rounds_won.blue, 1);
        assert_eq!(results.overall.rounds, 1);
        assert_eq!(results.overall.resolved, 1);
        assert_eq!(results.overall.detection_median_ms, Some(20_000));
        assert_eq!(results.overall.useless_actions, 1);
        assert_eq!(results.rounds[0].outcome, Some(RoundOutcome::Recovered));
        // The round being played: its live detection is served, its attack
        // is not, and it counts for nothing.
        assert_eq!(results.rounds[1].attack, None);
        assert_eq!(results.rounds[1].outcome, None);
        assert_eq!(results.rounds[1].detection_ms, Some(5000));
        assert!(results.red.attacks_by_target.len() == 1);
        assert!(results.rounds.iter().all(|round| round.keeps_the_secret()));
    }
}
