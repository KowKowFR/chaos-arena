//! Paths of the read API, from the root of the referee.

use crate::{RoundId, TournamentId};

/// Prefix of every endpoint of the read API.
pub const BASE: &str = "/api";

/// `GET`: the model catalogue.
pub const MODELS: &str = "/api/models";

/// `POST`: creates and starts a tournament.
pub const TOURNAMENTS: &str = "/api/tournaments";

/// `GET`: a usage report. Takes the parameters of a
/// [`UsageQuery`](super::UsageQuery).
pub const USAGE: &str = "/api/usage";

/// `GET`: the results of `tournament` and of the other tournaments of its
/// series.
#[must_use]
pub fn results(tournament: TournamentId) -> String {
    format!("{BASE}/tournaments/{tournament}/results")
}

/// `POST`: stops `tournament` while it runs.
#[must_use]
pub fn stop(tournament: TournamentId) -> String {
    format!("{BASE}/tournaments/{tournament}/stop")
}

/// `GET`: the log of `round`.
#[must_use]
pub fn log(round: RoundId) -> String {
    format!("{BASE}/rounds/{round}/log")
}

#[cfg(test)]
mod tests {
    use super::{log, results, stop, BASE, MODELS, TOURNAMENTS, USAGE};
    use crate::testing::{round_id, tournament_id};

    #[test]
    fn fixed_paths_sit_under_the_base() {
        assert_eq!(BASE, "/api");
        assert_eq!(MODELS, "/api/models");
        assert_eq!(TOURNAMENTS, "/api/tournaments");
        assert_eq!(USAGE, "/api/usage");
    }

    #[test]
    fn resource_paths_carry_the_id() {
        assert_eq!(
            results(tournament_id()),
            "/api/tournaments/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00/results"
        );
        assert_eq!(
            stop(tournament_id()),
            "/api/tournaments/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00/stop"
        );
        assert_eq!(
            log(round_id()),
            "/api/rounds/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01/log"
        );
    }
}
