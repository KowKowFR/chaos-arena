//! A tournament as the referee stores it.

use serde::{Deserialize, Serialize};

use super::TournamentConfig;
use crate::wire::wire_names;
use crate::{Timestamp, TournamentId};

/// Where a tournament stands.
///
/// In JSON: `"running"`, `"finished"` or `"stopped"`. A tournament starts as
/// soon as it is created, so there is no waiting state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TournamentStatus {
    /// Rounds are being played.
    Running,
    /// Every round of the configuration was played.
    Finished,
    /// The tournament ended before its last round and will not resume:
    /// the operator stopped it (`POST /api/tournaments/{id}/stop`, the
    /// reason is [`Tournament::OPERATOR_STOP_REASON`]), or the referee gave
    /// up on it (the target did not come back to green between two rounds).
    /// Its results cover the rounds that were played, and
    /// [`Tournament::stop_reason`] says why.
    Stopped,
}

wire_names!(TournamentStatus as "tournament status" {
    Running => "running",
    Finished => "finished",
    Stopped => "stopped",
});

impl TournamentStatus {
    /// The status that goes with an end time and a stop reason: `running`
    /// without an end time, `stopped` with a reason, `finished` otherwise.
    #[must_use]
    pub const fn of(ended: bool, stopped: bool) -> Self {
        match (ended, stopped) {
            (false, _) => Self::Running,
            (true, false) => Self::Finished,
            (true, true) => Self::Stopped,
        }
    }

    /// Whether the tournament is over, completely or not. The tournament
    /// runner waits for this.
    #[must_use]
    pub const fn is_over(self) -> bool {
        matches!(self, Self::Finished | Self::Stopped)
    }
}

/// A tournament: one matchup, played over a series of rounds.
///
/// The response of `POST /api/tournaments`, and the header of every matchup
/// of the [`TournamentResults`](super::TournamentResults).
///
/// ```json
/// {
///   "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
///   "config": { "red": { "kind": "random", "seed": 42 }, "blue": { "kind": "runbook" }, "...": "..." },
///   "status": "running",
///   "created_at": "2026-12-07T14:40:00Z",
///   "ended_at": null,
///   "stop_reason": null
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Tournament {
    /// Identifier of the tournament.
    pub id: TournamentId,
    /// The configuration as the referee uses it: every default is filled in,
    /// the seed of a random Red included.
    pub config: TournamentConfig,
    /// Where the tournament stands. It always agrees with `ended_at` and
    /// `stop_reason` ([`Tournament::new`]); it is sent so that no reader has
    /// to work it out.
    pub status: TournamentStatus,
    /// When the tournament was created, which is when it started.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub created_at: Timestamp,
    /// When the tournament became `finished` or `stopped`. `null` while it is
    /// running.
    #[cfg_attr(test, ts(as = "Option<String>"))]
    #[cfg_attr(
        feature = "openapi",
        schema(value_type = Option<String>, format = DateTime)
    )]
    pub ended_at: Option<Timestamp>,
    /// Why the tournament was stopped before its last round, for people:
    /// [`Tournament::OPERATOR_STOP_REASON`] when the operator stopped it,
    /// the referee's own reason otherwise. `null` unless the status is
    /// `stopped`.
    pub stop_reason: Option<String>,
}

impl Tournament {
    /// The [`stop_reason`](Self::stop_reason) of a tournament the operator
    /// stopped.
    pub const OPERATOR_STOP_REASON: &'static str = "stopped by the operator";

    /// A tournament, with the status that goes with its end.
    #[must_use]
    pub fn new(
        id: TournamentId,
        config: TournamentConfig,
        created_at: Timestamp,
        ended_at: Option<Timestamp>,
        stop_reason: Option<String>,
    ) -> Self {
        // A reason without an end is not a stop: the tournament runs.
        let stop_reason = stop_reason.filter(|_| ended_at.is_some());

        Self {
            id,
            config,
            status: TournamentStatus::of(ended_at.is_some(), stop_reason.is_some()),
            created_at,
            ended_at,
            stop_reason,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Tournament, TournamentStatus};
    use crate::read_api::{BluePlayer, RedPlayer, TournamentConfig};
    use crate::testing::{assert_json, assert_wire_names, timestamp, tournament_id, TOURNAMENT_ID};

    #[test]
    fn status_wire_names() {
        assert_wire_names(&TournamentStatus::ALL, &["running", "finished", "stopped"]);
    }

    #[test]
    fn a_tournament_is_over_when_finished_or_stopped() {
        assert!(!TournamentStatus::Running.is_over());
        assert!(TournamentStatus::Finished.is_over());
        assert!(TournamentStatus::Stopped.is_over());
    }

    #[test]
    fn the_status_follows_from_the_end_and_the_reason() {
        assert_eq!(
            TournamentStatus::of(false, false),
            TournamentStatus::Running
        );
        assert_eq!(TournamentStatus::of(false, true), TournamentStatus::Running);
        assert_eq!(
            TournamentStatus::of(true, false),
            TournamentStatus::Finished
        );
        assert_eq!(TournamentStatus::of(true, true), TournamentStatus::Stopped);
    }

    fn config() -> TournamentConfig {
        TournamentConfig {
            rounds: 5,
            ..TournamentConfig::new(RedPlayer::Random { seed: Some(42) }, BluePlayer::Runbook)
        }
    }

    #[test]
    fn new_gives_the_status_that_goes_with_the_end() {
        let created_at = timestamp("2026-12-07T14:40:00Z");
        let ended_at = Some(timestamp("2026-12-07T15:31:12Z"));
        let reason = Some("the target did not come back to green".to_owned());

        let running = Tournament::new(tournament_id(), config(), created_at, None, None);
        let finished = Tournament::new(tournament_id(), config(), created_at, ended_at, None);
        let stopped = Tournament::new(
            tournament_id(),
            config(),
            created_at,
            ended_at,
            reason.clone(),
        );
        let odd = Tournament::new(tournament_id(), config(), created_at, None, reason.clone());

        assert_eq!(running.status, TournamentStatus::Running);
        assert_eq!(finished.status, TournamentStatus::Finished);
        assert_eq!(stopped.status, TournamentStatus::Stopped);
        assert_eq!(stopped.stop_reason, reason);
        // A reason without an end is dropped.
        assert_eq!(odd, running);
    }

    #[test]
    fn tournament_json() {
        let tournament = Tournament::new(
            tournament_id(),
            config(),
            timestamp("2026-12-07T14:40:00Z"),
            Some(timestamp("2026-12-07T15:31:12Z")),
            Some("the target did not come back to green".to_owned()),
        );

        assert_json(
            &tournament,
            json!({
                "id": TOURNAMENT_ID,
                "config": {
                    "name": null,
                    "series": null,
                    "red": { "kind": "random", "seed": 42 },
                    "blue": { "kind": "runbook" },
                    "rounds": 5,
                    "max_round_duration_ms": 600_000,
                    "blue_budget": { "tool_calls": 30, "actions": 4 },
                    "faults": [
                        "pod_kill",
                        "network_latency",
                        "packet_loss",
                        "http_error",
                        "cpu_stress",
                        "memory_stress",
                        "bad_config",
                        "scale_to_zero"
                    ],
                    "alternate_roles": false,
                    "rules": {
                        "preset": "standard",
                        "max_faults": 2,
                        "intensity": "full",
                        "referee_repairs": true,
                        "relaxed_pairs": false
                    }
                },
                "status": "stopped",
                "created_at": "2026-12-07T14:40:00Z",
                "ended_at": "2026-12-07T15:31:12Z",
                "stop_reason": "the target did not come back to green"
            }),
        );
    }

    #[test]
    fn the_end_and_the_reason_may_be_omitted_on_input() {
        let tournament: Tournament = serde_json::from_value(json!({
            "id": TOURNAMENT_ID,
            "config": { "red": { "kind": "random" }, "blue": { "kind": "runbook" } },
            "status": "running",
            "created_at": "2026-12-07T14:40:00Z"
        }))
        .unwrap();

        assert_eq!(tournament.status, TournamentStatus::Running);
        assert_eq!(tournament.ended_at, None);
        assert_eq!(tournament.stop_reason, None);
    }
}
