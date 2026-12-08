//! The models a tournament may be played with.
//!
//! `POST /api/tournaments` checks the players of a configuration against
//! this catalogue ([`ModelCatalogue::problems`]): a model it does not list,
//! or a connection that is not set up, is an `invalid_config`.
//!
//! **Provisional, and static.** The models are those of M4-06 and of the
//! New match screen (`web/src/screens/new-match/models.ts`), with its speed
//! indicator. What the referee can actually reach is not known to it: the
//! model API key lives with the agents. So the catalogue declares the API
//! credits available, and the two other connections not: the `claude -p`
//! session is not in M4-06, and no local model is reachable under the
//! network policies of `arena-deploy`. No cost or duration estimate is known
//! yet. `GET /api/models` (M3-15) serves this value; whoever decides those
//! numbers changes them here.

use common::read_api::{
    Connection, ConnectionInfo, ModelCatalogue, ModelInfo, ModelSpeed, TournamentConfig,
};

/// The catalogue of the referee.
#[must_use]
pub fn catalogue() -> ModelCatalogue {
    let claude = |id: &str, name: &str, speed| ModelInfo {
        id: id.to_owned(),
        name: name.to_owned(),
        connections: vec![Connection::ApiCredits, Connection::ClaudeCodeSession],
        speed,
        round_cost_as_red_micro_usd: None,
        round_cost_as_blue_micro_usd: None,
    };

    ModelCatalogue {
        models: vec![
            claude("claude-opus-5-5", "Claude Opus 5.5", ModelSpeed::Slow),
            claude("claude-sonnet-5-5", "Claude Sonnet 5.5", ModelSpeed::Medium),
            claude("claude-haiku-5-5", "Claude Haiku 5.5", ModelSpeed::Fast),
            claude("claude-fable-5-2", "Claude Fable 5.2", ModelSpeed::Slow),
            ModelInfo {
                id: "llama3.3".to_owned(),
                name: "Llama 3.3".to_owned(),
                connections: vec![Connection::LocalOllama],
                speed: ModelSpeed::Slow,
                round_cost_as_red_micro_usd: None,
                round_cost_as_blue_micro_usd: None,
            },
        ],
        connections: vec![
            ConnectionInfo {
                connection: Connection::ApiCredits,
                available: true,
            },
            ConnectionInfo {
                connection: Connection::ClaudeCodeSession,
                available: false,
            },
            ConnectionInfo {
                connection: Connection::LocalOllama,
                available: false,
            },
        ],
        default_config: TournamentConfig::default(),
        round_duration_estimate_ms: None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use common::read_api::{
        AiPlayer, BluePlayer, ConfigError, Connection, RedPlayer, TournamentConfig,
    };
    use common::Side;

    use super::catalogue;

    #[test]
    fn the_default_configuration_and_the_baselines_can_play() {
        let catalogue = catalogue();
        let baselines =
            TournamentConfig::new(RedPlayer::Random { seed: None }, BluePlayer::Runbook);

        assert!(catalogue.problems(&catalogue.default_config).is_empty());
        assert_eq!(catalogue.default_config, TournamentConfig::default());
        assert!(catalogue.problems(&baselines).is_empty());
    }

    #[test]
    fn every_claude_model_of_the_new_match_screen_is_offered_on_the_api_credits() {
        let catalogue = catalogue();

        for id in [
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            "claude-fable-5-2",
        ] {
            let config = TournamentConfig::new(
                RedPlayer::Ai(AiPlayer::new(id)),
                BluePlayer::Ai(AiPlayer::new(id)),
            );
            assert!(catalogue.problems(&config).is_empty(), "{id}");
        }
        let ids: BTreeSet<&str> = catalogue
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect();
        assert_eq!(ids.len(), catalogue.models.len());
    }

    #[test]
    fn unknown_models_and_connections_that_are_not_set_up_are_problems() {
        let catalogue = catalogue();
        let config = TournamentConfig::new(
            RedPlayer::Ai(AiPlayer::new("gpt-7")),
            BluePlayer::Ai(AiPlayer {
                model: "llama3.3".to_owned(),
                connection: Connection::LocalOllama,
            }),
        );

        assert_eq!(
            catalogue.problems(&config),
            [
                ConfigError::UnknownModel {
                    side: Side::Red,
                    model: "gpt-7".to_owned()
                },
                ConfigError::ConnectionUnavailable {
                    side: Side::Blue,
                    connection: Connection::LocalOllama
                }
            ]
        );
    }
}
