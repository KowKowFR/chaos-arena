//! The models a tournament may be played with.
//!
//! `POST /api/tournaments` checks the players of a configuration against
//! this catalogue ([`ModelCatalogue::problems`]): a model it does not list,
//! or a connection that is not set up, is an `invalid_config`.
//!
//! **Known models, and discovered ones.** The catalogue is two lists:
//!
//! - the known models, written here: those of M4-06 and of the New match
//!   screen, with their speed indicator, and a local Llama 3.3. They are
//!   always offered, in this order, under these names;
//! - the Claude models the agents discovered. The key of the Claude API
//!   lives with the agents, not with the referee: they list the models it
//!   can use at their start and every few hours, and send the list to
//!   `POST /agents/models`, kept in memory in [`DiscoveredModels`]. Those the
//!   known list lacks follow it, the most recent first, under the name the
//!   API gives them, on the same connections as the known Claude models,
//!   with a speed guessed from their id ([`guessed_speed`]). A new Claude
//!   model therefore shows up without a release of the referee. Until the
//!   agents have sent a list (and after a restart of the referee, until they
//!   send it again) the catalogue is the known list alone.
//!
//! The catalogue declares the API credits available, and the two other
//! connections not: the `claude -p` session is not in M4-06, and no local
//! model is reachable under the network policies of `arena-deploy`. No cost
//! or duration estimate is known yet. `GET /api/models` (M3-15) serves this
//! value and `POST /api/tournaments` checks against it, both from
//! [`DiscoveredModels::catalogue`]; whoever decides those numbers changes
//! them here.

use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock};

use common::agent_api::OfferedModel;
use common::read_api::{
    Connection, ConnectionInfo, ModelCatalogue, ModelInfo, ModelSpeed, TournamentConfig,
};

/// The Claude models the agents last sent (`POST /agents/models`), in
/// memory. Cheap to clone: clones share the list.
#[derive(Debug, Clone, Default)]
pub struct DiscoveredModels(Arc<RwLock<Vec<OfferedModel>>>);

impl DiscoveredModels {
    /// Replaces the list with `models`.
    pub fn replace(&self, models: Vec<OfferedModel>) {
        // A writer that panicked left a whole list: keep using it.
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = models;
    }

    /// The list the agents last sent, empty until they send one.
    #[must_use]
    pub fn get(&self) -> Vec<OfferedModel> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The catalogue of the referee with these discovered models.
    #[must_use]
    pub fn catalogue(&self) -> ModelCatalogue {
        catalogue(&self.get())
    }
}

/// The speed indicator of a model the referee does not know, from its id:
/// slow for an Opus, fast for a Haiku, medium for a Sonnet and for anything
/// else.
#[must_use]
pub fn guessed_speed(id: &str) -> ModelSpeed {
    if id.contains("opus") {
        ModelSpeed::Slow
    } else if id.contains("haiku") {
        ModelSpeed::Fast
    } else {
        ModelSpeed::Medium
    }
}

/// A Claude model, offered on the API credits and on the `claude -p`
/// session.
fn claude(id: &str, name: &str, speed: ModelSpeed) -> ModelInfo {
    ModelInfo {
        id: id.to_owned(),
        name: name.to_owned(),
        connections: vec![Connection::ApiCredits, Connection::ClaudeCodeSession],
        speed,
        round_cost_as_red_micro_usd: None,
        round_cost_as_blue_micro_usd: None,
    }
}

/// The catalogue of the referee: the known models, then the `discovered`
/// ones it does not list, the most recent first (those without a date last,
/// in the order they were sent), each once.
#[must_use]
pub fn catalogue(discovered: &[OfferedModel]) -> ModelCatalogue {
    let mut models = known_models();
    let mut seen: HashSet<String> = models.iter().map(|model| model.id.clone()).collect();
    let mut new: Vec<&OfferedModel> = discovered
        .iter()
        .filter(|model| seen.insert(model.id.clone()))
        .collect();
    // Stable: equal dates keep the order they were sent in.
    new.sort_by(|a, b| match (a.created_at, b.created_at) {
        (Some(a), Some(b)) => b.cmp(&a),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    models.extend(
        new.into_iter()
            .map(|model| claude(&model.id, &model.display_name, guessed_speed(&model.id))),
    );

    ModelCatalogue {
        models,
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

/// The models the referee knows, in the order the New match screen lists
/// them.
fn known_models() -> Vec<ModelInfo> {
    vec![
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
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use common::agent_api::OfferedModel;
    use common::read_api::{
        AiPlayer, BluePlayer, ConfigError, Connection, ModelCatalogue, ModelSpeed, RedPlayer,
        TournamentConfig,
    };
    use common::Side;

    use super::{guessed_speed, DiscoveredModels};

    /// The catalogue before the agents sent anything.
    fn catalogue() -> ModelCatalogue {
        super::catalogue(&[])
    }

    fn offered(id: &str, name: &str, created_at: Option<&str>) -> OfferedModel {
        OfferedModel {
            id: id.to_owned(),
            display_name: name.to_owned(),
            created_at: created_at.map(|date| date.parse().unwrap()),
        }
    }

    fn ids(catalogue: &ModelCatalogue) -> Vec<&str> {
        catalogue
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect()
    }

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

    #[test]
    fn discovered_models_follow_the_known_ones_the_most_recent_first() {
        let discovered = [
            offered(
                "claude-opus-5-5",
                "Opus, as the API names it",
                Some("2026-11-24T00:00:00Z"),
            ),
            offered(
                "claude-sonnet-6-0",
                "Claude Sonnet 6",
                Some("2027-01-10T00:00:00Z"),
            ),
            offered("claude-nova-1-0", "Claude Nova 1", None),
            offered(
                "claude-opus-6-0",
                "Claude Opus 6",
                Some("2027-02-01T00:00:00Z"),
            ),
            offered(
                "claude-haiku-6-0",
                "Claude Haiku 6",
                Some("2026-12-01T00:00:00Z"),
            ),
            offered(
                "claude-opus-6-0",
                "Claude Opus 6, again",
                Some("2027-02-01T00:00:00Z"),
            ),
        ];

        let catalogue = super::catalogue(&discovered);

        assert_eq!(
            ids(&catalogue),
            [
                "claude-opus-5-5",
                "claude-sonnet-5-5",
                "claude-haiku-5-5",
                "claude-fable-5-2",
                "llama3.3",
                "claude-opus-6-0",
                "claude-sonnet-6-0",
                "claude-haiku-6-0",
                "claude-nova-1-0",
            ]
        );
        // A known model keeps its name; a new one takes the API's, once.
        assert_eq!(catalogue.models[0].name, "Claude Opus 5.5");
        let opus = &catalogue.models[5];
        assert_eq!(opus.name, "Claude Opus 6");
        assert_eq!(
            opus.connections,
            [Connection::ApiCredits, Connection::ClaudeCodeSession]
        );
        assert_eq!(opus.speed, ModelSpeed::Slow);
        assert_eq!(opus.round_cost_as_red_micro_usd, None);
        assert_eq!(opus.round_cost_as_blue_micro_usd, None);
        assert_eq!(catalogue.models[8].speed, ModelSpeed::Medium);
    }

    #[test]
    fn a_discovered_model_can_play_on_the_api_credits() {
        let catalogue = super::catalogue(&[offered("claude-opus-6-0", "Claude Opus 6", None)]);
        let config = TournamentConfig::new(
            RedPlayer::Ai(AiPlayer::new("claude-opus-6-0")),
            BluePlayer::Ai(AiPlayer::new("claude-opus-6-0")),
        );

        assert!(catalogue.problems(&config).is_empty());
        assert_eq!(super::catalogue(&[]).problems(&config).len(), 2);
    }

    #[test]
    fn the_speed_of_an_unknown_model_is_guessed_from_its_id() {
        assert_eq!(guessed_speed("claude-opus-6-0"), ModelSpeed::Slow);
        assert_eq!(guessed_speed("claude-sonnet-6-0"), ModelSpeed::Medium);
        assert_eq!(guessed_speed("claude-haiku-6-0"), ModelSpeed::Fast);
        assert_eq!(guessed_speed("claude-nova-1-0"), ModelSpeed::Medium);
    }

    #[test]
    fn the_discovered_list_is_replaced_and_shared_by_clones() {
        let models = DiscoveredModels::default();
        assert!(models.get().is_empty());
        assert_eq!(models.catalogue(), catalogue());

        let clone = models.clone();
        clone.replace(vec![offered("claude-opus-6-0", "Claude Opus 6", None)]);
        assert_eq!(models.get().len(), 1);
        assert_eq!(ids(&models.catalogue()).last(), Some(&"claude-opus-6-0"));

        clone.replace(Vec::new());
        assert_eq!(models.catalogue(), catalogue());
    }
}
