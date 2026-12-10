//! The model catalogue: what the New match screen offers.

use serde::{Deserialize, Serialize};

use super::{ConfigError, Connection, TournamentConfig};
use crate::wire::wire_names;
use crate::Side;

/// How fast a model answers, on the three-bar indicator of the New match
/// screen.
///
/// In JSON: `"slow"`, `"medium"` or `"fast"` (one, two or three bars).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ModelSpeed {
    /// One bar.
    Slow,
    /// Two bars.
    Medium,
    /// Three bars.
    Fast,
}

wire_names!(ModelSpeed as "model speed" {
    Slow => "slow",
    Medium => "medium",
    Fast => "fast",
});

/// One model a side can be played with.
///
/// ```json
/// {
///   "id": "claude-opus-5-5",
///   "name": "Claude Opus 5.5",
///   "connections": ["api_credits", "claude_code_session"],
///   "speed": "slow",
///   "round_cost_as_red_micro_usd": 120000,
///   "round_cost_as_blue_micro_usd": 430000
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ModelInfo {
    /// Identifier of the model: the value of
    /// [`AiPlayer::model`](super::AiPlayer::model) and of
    /// [`LlmUsage::model`](crate::LlmUsage::model), e.g. `"claude-opus-5-5"`.
    pub id: String,
    /// Name for people, e.g. `"Claude Opus 5.5"`. The badge and the
    /// description of the model rows are copy of the UI, keyed by `id`.
    pub name: String,
    /// The connections this model can be reached through. Never empty.
    pub connections: Vec<Connection>,
    /// The speed indicator of the model row.
    pub speed: ModelSpeed,
    /// What one round is expected to cost when this model plays Red on the
    /// API credits, in millionths of a US dollar. `null` when the referee
    /// has nothing to estimate it from. See [`ModelCatalogue::estimate`].
    pub round_cost_as_red_micro_usd: Option<u64>,
    /// The same when this model plays Blue.
    pub round_cost_as_blue_micro_usd: Option<u64>,
}

impl ModelInfo {
    /// The expected cost of one round with this model on `side`.
    #[must_use]
    pub const fn round_cost_micro_usd(&self, side: Side) -> Option<u64> {
        match side {
            Side::Red => self.round_cost_as_red_micro_usd,
            Side::Blue => self.round_cost_as_blue_micro_usd,
        }
    }
}

/// Whether a [`Connection`] is set up on the referee's side.
///
/// ```json
/// { "connection": "api_credits", "available": true }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ConnectionInfo {
    /// The connection.
    pub connection: Connection,
    /// `true` when tournaments can use it now: the API key is present, the
    /// `claude -p` session is logged in, Ollama answers. The "account linked"
    /// badge of the New match screen.
    pub available: bool,
}

/// The response of `GET /api/models`: everything the New match screen needs
/// to build a [`TournamentConfig`].
///
/// The response is small and bounded by the catalogue: it is not paginated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ModelCatalogue {
    /// The models, in the order the screen lists them. Model ids are unique.
    pub models: Vec<ModelInfo>,
    /// The three connections, each once, in the order of [`Connection`].
    pub connections: Vec<ConnectionInfo>,
    /// The configuration the screen starts from. It is valid, its models are
    /// in `models`, and it is the single place the defaults of the design
    /// (Red on Sonnet, Blue on Opus, 20 rounds, ...) reach the UI from.
    pub default_config: TournamentConfig,
    /// How long one round is expected to last, pauses between rounds
    /// included, in milliseconds. `null` when the referee has nothing to
    /// estimate it from. See [`ModelCatalogue::estimate`].
    pub round_duration_estimate_ms: Option<u64>,
}

/// What a tournament is expected to take, for the summary bar of the New
/// match screen. Not a wire type: see [`ModelCatalogue::estimate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TournamentEstimate {
    /// Expected duration of the whole tournament, in milliseconds.
    pub duration_ms: Option<u64>,
    /// Expected consumption of API credits, in millionths of a US dollar.
    /// `Some(0)` when no side plays on the API credits ("no credits
    /// consumed").
    pub credits_micro_usd: Option<u64>,
}

impl ModelCatalogue {
    /// The model with this id.
    #[must_use]
    pub fn model(&self, id: &str) -> Option<&ModelInfo> {
        self.models.iter().find(|model| model.id == id)
    }

    /// Whether `connection` is listed as available.
    #[must_use]
    pub fn is_available(&self, connection: Connection) -> bool {
        self.connections
            .iter()
            .any(|info| info.connection == connection && info.available)
    }

    /// The players of `config` checked against the catalogue, Red first;
    /// empty when both can play. For each AI player, in this order and
    /// stopping at the first problem of the side:
    ///
    /// 1. its model is in the catalogue ([`ConfigError::UnknownModel`]);
    /// 2. the model is offered on its connection
    ///    ([`ConfigError::ModelNotOnConnection`]);
    /// 3. the connection is available
    ///    ([`ConfigError::ConnectionUnavailable`]).
    ///
    /// Baselines need nothing from the catalogue.
    #[must_use]
    pub fn problems(&self, config: &TournamentConfig) -> Vec<ConfigError> {
        let mut problems = Vec::new();

        for side in Side::ALL {
            let Some(player) = config.ai(side) else {
                continue;
            };
            let Some(model) = self.model(&player.model) else {
                problems.push(ConfigError::UnknownModel {
                    side,
                    model: player.model.clone(),
                });
                continue;
            };
            if !model.connections.contains(&player.connection) {
                problems.push(ConfigError::ModelNotOnConnection {
                    side,
                    model: player.model.clone(),
                    connection: player.connection,
                });
            } else if !self.is_available(player.connection) {
                problems.push(ConfigError::ConnectionUnavailable {
                    side,
                    connection: player.connection,
                });
            }
        }

        problems
    }

    /// The estimate the summary bar shows for `config`. The UI computes the
    /// same numbers from the same fields of this catalogue:
    ///
    /// - `duration_ms` = `config.rounds` × `round_duration_estimate_ms`;
    ///   `None` when the latter is `null`.
    /// - `credits_micro_usd` = the sum over the rounds of (Red's share +
    ///   Blue's share), with the players of each round
    ///   ([`TournamentConfig::players_in_round`]): `config.rounds` × the
    ///   shares of the configuration, unless the tournament alternates roles,
    ///   when the even rounds are priced with the two models the other way
    ///   round. The share of a side is the `round_cost_as_<side>_micro_usd`
    ///   of its model when the side is an AI player on
    ///   [`Connection::ApiCredits`], and zero otherwise (a baseline, a
    ///   `claude -p` session, Ollama). `None` when a share is needed and its
    ///   model is unknown or has a `null` cost.
    ///
    /// Both are estimates of the referee, not bounds: how it fills the
    /// per-round numbers is its own rule.
    #[must_use]
    pub fn estimate(&self, config: &TournamentConfig) -> TournamentEstimate {
        let rounds = u64::from(config.rounds);
        let even_rounds = rounds / 2;
        let odd_rounds = rounds - even_rounds;

        let round_cost = |number: u32| {
            let players = config.players_in_round(number);
            let share = |side: Side| match players.ai(side) {
                Some(player) if player.connection == Connection::ApiCredits => self
                    .model(&player.model)
                    .and_then(|model| model.round_cost_micro_usd(side)),
                _ => Some(0),
            };
            share(Side::Red)
                .zip(share(Side::Blue))
                .map(|(red, blue)| red.saturating_add(blue))
        };
        let credits_micro_usd = round_cost(1).zip(round_cost(2)).map(|(odd, even)| {
            odd_rounds
                .saturating_mul(odd)
                .saturating_add(even_rounds.saturating_mul(even))
        });

        TournamentEstimate {
            duration_ms: self
                .round_duration_estimate_ms
                .map(|round| rounds.saturating_mul(round)),
            credits_micro_usd,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ConnectionInfo, ModelCatalogue, ModelSpeed, TournamentEstimate};
    use crate::read_api::{
        samples, AiPlayer, BluePlayer, ConfigError, Connection, RedPlayer, TournamentConfig,
    };
    use crate::testing::{assert_json, assert_wire_names};
    use crate::Side;

    fn on(connection: Connection, model: &str) -> AiPlayer {
        AiPlayer {
            model: model.to_owned(),
            connection,
        }
    }

    #[test]
    fn model_speed_wire_names() {
        assert_wire_names(&ModelSpeed::ALL, &["slow", "medium", "fast"]);
        assert!(ModelSpeed::Slow < ModelSpeed::Fast);
    }

    #[test]
    fn model_info_json() {
        let catalogue = samples::model_catalogue();

        assert_json(
            catalogue.model("claude-opus-5-5").unwrap(),
            json!({
                "id": "claude-opus-5-5",
                "name": "Claude Opus 5.5",
                "connections": ["api_credits", "claude_code_session"],
                "speed": "slow",
                "round_cost_as_red_micro_usd": 120_000,
                "round_cost_as_blue_micro_usd": 430_000
            }),
        );
        assert_json(
            catalogue.model("llama3.3").unwrap(),
            json!({
                "id": "llama3.3",
                "name": "Local model (Ollama)",
                "connections": ["local_ollama"],
                "speed": "slow",
                "round_cost_as_red_micro_usd": null,
                "round_cost_as_blue_micro_usd": null
            }),
        );
    }

    #[test]
    fn catalogue_json() {
        let catalogue = ModelCatalogue {
            models: Vec::new(),
            connections: vec![
                ConnectionInfo {
                    connection: Connection::ApiCredits,
                    available: true,
                },
                ConnectionInfo {
                    connection: Connection::LocalOllama,
                    available: false,
                },
            ],
            default_config: TournamentConfig::new(
                RedPlayer::Random { seed: None },
                BluePlayer::Runbook,
            ),
            round_duration_estimate_ms: None,
        };

        assert_json(
            &catalogue,
            json!({
                "models": [],
                "connections": [
                    { "connection": "api_credits", "available": true },
                    { "connection": "local_ollama", "available": false }
                ],
                "default_config": {
                    "name": null,
                    "series": null,
                    "red": { "kind": "random", "seed": null },
                    "blue": { "kind": "runbook" },
                    "rounds": 20,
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
                "round_duration_estimate_ms": null
            }),
        );
    }

    #[test]
    fn the_sample_catalogue_offers_its_default_config() {
        let catalogue = samples::model_catalogue();

        assert_eq!(catalogue.default_config, TournamentConfig::default());
        assert_eq!(catalogue.default_config.problems(), []);
        assert_eq!(catalogue.problems(&catalogue.default_config), []);
        for config in samples::tournament_configs() {
            assert_eq!(catalogue.problems(&config), []);
        }
    }

    #[test]
    fn players_are_checked_against_the_catalogue() {
        let catalogue = samples::model_catalogue();
        let config = TournamentConfig::new(
            RedPlayer::Ai(on(Connection::ApiCredits, "gpt-9")),
            BluePlayer::Ai(on(Connection::ApiCredits, "llama3.3")),
        );

        assert_eq!(
            catalogue.problems(&config),
            [
                ConfigError::UnknownModel {
                    side: Side::Red,
                    model: "gpt-9".to_owned(),
                },
                ConfigError::ModelNotOnConnection {
                    side: Side::Blue,
                    model: "llama3.3".to_owned(),
                    connection: Connection::ApiCredits,
                },
            ]
        );
    }

    #[test]
    fn an_unavailable_connection_is_a_problem() {
        let catalogue = samples::model_catalogue();
        let config = TournamentConfig::new(
            RedPlayer::Random { seed: None },
            BluePlayer::Ai(on(Connection::LocalOllama, "llama3.3")),
        );

        assert!(!catalogue.is_available(Connection::LocalOllama));
        assert_eq!(
            catalogue.problems(&config),
            [ConfigError::ConnectionUnavailable {
                side: Side::Blue,
                connection: Connection::LocalOllama,
            }]
        );
    }

    #[test]
    fn baselines_need_nothing_from_the_catalogue() {
        let catalogue = ModelCatalogue {
            models: Vec::new(),
            connections: Vec::new(),
            ..samples::model_catalogue()
        };
        let baselines =
            TournamentConfig::new(RedPlayer::Random { seed: Some(1) }, BluePlayer::Runbook);

        assert_eq!(catalogue.problems(&baselines), []);
    }

    #[test]
    fn estimate_multiplies_the_per_round_numbers_by_the_rounds() {
        let catalogue = samples::model_catalogue();
        let config = TournamentConfig {
            rounds: 10,
            ..TournamentConfig::default()
        };

        // Red on Sonnet (80 000 per round), Blue on Opus (430 000 per round).
        assert_eq!(
            catalogue.estimate(&config),
            TournamentEstimate {
                duration_ms: Some(10 * 1_080_000),
                credits_micro_usd: Some(10 * (80_000 + 430_000)),
            }
        );
    }

    #[test]
    fn a_tournament_that_alternates_roles_prices_each_model_in_both_roles() {
        let catalogue = samples::model_catalogue();
        let config = TournamentConfig {
            rounds: 5,
            alternate_roles: true,
            ..TournamentConfig::default()
        };

        // Rounds 1, 3 and 5: Sonnet attacks (80 000), Opus defends (430 000).
        // Rounds 2 and 4: Opus attacks, Sonnet defends.
        let opus_red = catalogue
            .model("claude-opus-5-5")
            .and_then(|model| model.round_cost_micro_usd(Side::Red))
            .unwrap();
        let sonnet_blue = catalogue
            .model("claude-sonnet-5-5")
            .and_then(|model| model.round_cost_micro_usd(Side::Blue))
            .unwrap();
        assert_eq!(
            catalogue.estimate(&config).credits_micro_usd,
            Some(3 * (80_000 + 430_000) + 2 * (opus_red + sonnet_blue))
        );

        // A baseline cannot swap: every round is priced as configured.
        let baseline = TournamentConfig {
            rounds: 4,
            alternate_roles: true,
            ..TournamentConfig::new(
                RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5")),
                BluePlayer::Runbook,
            )
        };
        assert_eq!(
            catalogue.estimate(&baseline).credits_micro_usd,
            Some(4 * 80_000)
        );
    }

    #[test]
    fn only_ai_players_on_the_api_credits_consume_credits() {
        let catalogue = samples::model_catalogue();
        let baseline_blue = TournamentConfig::new(
            RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5")),
            BluePlayer::Runbook,
        );
        let no_credits = TournamentConfig::new(
            RedPlayer::Ai(on(Connection::ClaudeCodeSession, "claude-sonnet-5-5")),
            BluePlayer::Ai(on(Connection::LocalOllama, "llama3.3")),
        );

        assert_eq!(
            catalogue.estimate(&baseline_blue).credits_micro_usd,
            Some(20 * 80_000)
        );
        assert_eq!(catalogue.estimate(&no_credits).credits_micro_usd, Some(0));
    }

    #[test]
    fn estimate_is_unknown_when_a_number_is_missing() {
        let mut catalogue = samples::model_catalogue();
        let unknown_model =
            TournamentConfig::new(RedPlayer::Ai(AiPlayer::new("gpt-9")), BluePlayer::Runbook);

        assert_eq!(catalogue.estimate(&unknown_model).credits_micro_usd, None);

        catalogue.round_duration_estimate_ms = None;
        catalogue.models[0].round_cost_as_blue_micro_usd = None;
        assert_eq!(
            catalogue.estimate(&TournamentConfig::default()),
            TournamentEstimate {
                duration_ms: None,
                credits_micro_usd: None,
            }
        );
    }

    #[test]
    fn estimate_saturates_instead_of_overflowing() {
        let mut catalogue = samples::model_catalogue();
        catalogue.round_duration_estimate_ms = Some(u64::MAX);

        assert_eq!(
            catalogue.estimate(&TournamentConfig::default()).duration_ms,
            Some(u64::MAX)
        );
    }
}
