//! The model of each round.
//!
//! The referee tells each side who plays it in the round
//! ([`RoundStatus::player`](common::agent_api::RoundStatus::player)), from
//! the configuration of the round's tournament. [`Models`] turns that into
//! the model an agent plays the round with:
//!
//! | The referee says | The round is played with | [`Source`] |
//! | --- | --- | --- |
//! | a model (`"kind": "ai"`) | that model, on its connection | [`Source::Round`] |
//! | nothing (`null`, or a referee that does not send the field) | the model of the process's configuration (`RED_MODEL` or `BLUE_MODEL`) | [`Source::Configured`] |
//! | a baseline (`random`, `runbook`) | no model: [`RoundModel::Baseline`] | |
//!
//! A model that cannot be built (a connection the agents do not serve, such
//! as `claude_code_session`; a model the connection does not offer; no key
//! of the Claude API) gives [`RoundModel::Unavailable`] with the reason: the
//! round is played without its model, and the next round is tried afresh. An
//! Ollama that does not answer is not known here: building an
//! [`OllamaLlm`](super::OllamaLlm) sends nothing, so it shows as a failed
//! model call of the round.
//!
//! # The prompt cache
//!
//! The model of the previous round is kept, and given again as long as the
//! referee asks for the same model on the same connection: every request of
//! a round, and the next round's, go through the same client, so the cache
//! of the Claude API reads the system prompt and the tools the previous
//! request wrote. A round with another model builds another client; the
//! cache of the new model starts empty, which costs one cache write.

use std::fmt;
use std::sync::Arc;

use common::agent_api::Player;
use common::read_api::{AiPlayer, Connection};

use super::select::{model_for, Baseline, LlmConfig, SelectError};
use super::Llm;

/// Builds the model of a player.
type Build<L> = Box<dyn Fn(&AiPlayer) -> Result<L, SelectError> + Send + Sync>;

/// Where the model of a round comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The referee named it: the player of the round's tournament.
    Round,
    /// The referee named none: the model of the process's configuration.
    Configured,
}

impl Source {
    /// A short name for logs: `round` or `configured`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Configured => "configured",
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What plays a side in one round.
#[derive(Debug)]
pub enum RoundModel<L> {
    /// A model, ready to be asked.
    Model {
        /// The model.
        llm: Arc<L>,
        /// Its connection.
        connection: Connection,
        /// Whether the referee named it.
        source: Source,
    },
    /// The configuration of the round's tournament has the baseline of the
    /// side play it, and an agent of a model does not play a baseline.
    Baseline(Baseline),
    /// The model cannot be used in this process.
    Unavailable {
        /// The player that was asked for.
        player: AiPlayer,
        /// Whether the referee named it.
        source: Source,
        /// Why it cannot be used.
        error: SelectError,
    },
}

impl<L: Llm> RoundModel<L> {
    /// What plays, as logs and summaries name it: the model's identifier,
    /// the one that was asked for when it cannot be used, or `random` and
    /// `runbook` for a baseline.
    #[must_use]
    pub fn name(&self) -> String {
        match self {
            Self::Model { llm, .. } => llm.model().to_owned(),
            Self::Baseline(Baseline::Random { .. }) => "random".to_owned(),
            Self::Baseline(Baseline::Runbook) => "runbook".to_owned(),
            Self::Unavailable { player, .. } => player.model.trim().to_owned(),
        }
    }

    /// Why no model plays the round, as one sentence; `None` when one does.
    #[must_use]
    pub fn why_not(&self) -> Option<String> {
        match self {
            Self::Model { .. } => None,
            Self::Baseline(baseline) => Some(format!(
                "the tournament has the {} baseline play this side, and this agent plays models \
                 only",
                match baseline {
                    Baseline::Random { .. } => "random",
                    Baseline::Runbook => "runbook",
                }
            )),
            Self::Unavailable { error, .. } => Some(error.to_string()),
        }
    }
}

/// The models of one side, round after round: the one the referee names
/// for the round, or the configured one when it names none. See the
/// [module documentation](self).
pub struct Models<L> {
    /// What builds a model; `None` for a single model given at the start.
    build: Option<Build<L>>,
    /// The model played when the referee names none.
    configured: AiPlayer,
    /// The model of the previous round, kept for the prompt cache.
    current: Option<(AiPlayer, Arc<L>)>,
}

impl<L> fmt::Debug for Models<L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Models")
            .field("configured", &self.configured)
            .field("current", &self.current.as_ref().map(|(player, _)| player))
            .field("fixed", &self.build.is_none())
            .finish()
    }
}

impl Models<Box<dyn Llm>> {
    /// The models of the process: each one built with
    /// [`model_for`] from `config`, and `configured` when the referee names
    /// none.
    #[must_use]
    pub fn select(configured: AiPlayer, config: LlmConfig) -> Self {
        Self::new(configured, move |player| model_for(player, &config))
    }
}

impl<L: Llm> Models<L> {
    /// Models built by `build`, `configured` when the referee names none.
    #[must_use]
    pub fn new(
        configured: AiPlayer,
        build: impl Fn(&AiPlayer) -> Result<L, SelectError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            build: Some(Box::new(build)),
            configured,
            current: None,
        }
    }

    /// One model for every round, whoever the referee names: for tests, and
    /// for runs that measure one model whatever the tournament says.
    #[must_use]
    pub fn fixed(llm: L) -> Self {
        let player = AiPlayer::new(llm.model());
        Self {
            build: None,
            configured: player.clone(),
            current: Some((player, Arc::new(llm))),
        }
    }

    /// The model played when the referee names none.
    #[must_use]
    pub const fn configured(&self) -> &AiPlayer {
        &self.configured
    }

    /// What plays the round whose player the referee gave as `player`.
    ///
    /// The model of the previous round is given again when it is the same
    /// model on the same connection; another one is built. A model that
    /// cannot be built leaves the previous one kept for a later round.
    pub fn for_round(&mut self, player: Option<&Player>) -> RoundModel<L> {
        let (wanted, source) = match player {
            Some(Player::Ai(ai)) => (ai.clone(), Source::Round),
            Some(Player::Random { seed }) => {
                return RoundModel::Baseline(Baseline::Random { seed: *seed })
            }
            Some(Player::Runbook) => return RoundModel::Baseline(Baseline::Runbook),
            None => (self.configured.clone(), Source::Configured),
        };

        let Some(build) = &self.build else {
            // A single model plays every round.
            if let Some((player, llm)) = &self.current {
                return RoundModel::Model {
                    llm: Arc::clone(llm),
                    connection: player.connection,
                    source,
                };
            }
            return RoundModel::Unavailable {
                player: wanted,
                source,
                error: SelectError::BlankModel,
            };
        };

        if let Some((player, llm)) = &self.current {
            if same_model(player, &wanted) {
                return RoundModel::Model {
                    llm: Arc::clone(llm),
                    connection: player.connection,
                    source,
                };
            }
        }
        match build(&wanted) {
            Ok(llm) => {
                let llm = Arc::new(llm);
                let connection = wanted.connection;
                self.current = Some((wanted, Arc::clone(&llm)));
                RoundModel::Model {
                    llm,
                    connection,
                    source,
                }
            }
            Err(error) => RoundModel::Unavailable {
                player: wanted,
                source,
                error,
            },
        }
    }
}

impl<L: Llm> From<L> for Models<L> {
    /// [`Models::fixed`].
    fn from(llm: L) -> Self {
        Self::fixed(llm)
    }
}

/// Whether two players name the same model on the same connection, as
/// [`model_for`] reads them.
fn same_model(a: &AiPlayer, b: &AiPlayer) -> bool {
    a.connection == b.connection && a.model.trim() == b.model.trim()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use common::read_api::Connection;

    use super::*;
    use crate::llm::fake::FakeLlm;

    /// Models that are fakes named after the player, counting the builds.
    fn fakes(configured: &str) -> (Models<FakeLlm>, Arc<AtomicUsize>) {
        let built = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&built);
        let models = Models::new(AiPlayer::new(configured), move |player: &AiPlayer| {
            if player.connection == Connection::ClaudeCodeSession {
                return Err(SelectError::UnsupportedConnection {
                    connection: player.connection,
                });
            }
            count.fetch_add(1, Ordering::SeqCst);
            Ok(FakeLlm::new(player.model.trim()))
        });
        (models, built)
    }

    fn ai(model: &str) -> Player {
        Player::Ai(AiPlayer::new(model))
    }

    fn played(model: RoundModel<FakeLlm>) -> (String, Source) {
        match model {
            RoundModel::Model { llm, source, .. } => (llm.model().to_owned(), source),
            other => panic!("expected a model, got {other:?}"),
        }
    }

    #[test]
    fn the_model_the_referee_names_plays_and_the_configured_one_only_without_it() {
        let (mut models, _) = fakes("claude-opus-5-5");

        assert_eq!(
            played(models.for_round(Some(&ai("claude-haiku-5-5")))),
            ("claude-haiku-5-5".to_owned(), Source::Round)
        );
        assert_eq!(
            played(models.for_round(None)),
            ("claude-opus-5-5".to_owned(), Source::Configured)
        );
        assert_eq!(models.configured(), &AiPlayer::new("claude-opus-5-5"));
    }

    #[test]
    fn the_same_model_is_kept_from_round_to_round_and_another_is_built() {
        let (mut models, built) = fakes("claude-opus-5-5");

        let RoundModel::Model { llm: first, .. } = models.for_round(Some(&ai("claude-sonnet-5-5")))
        else {
            panic!("expected a model");
        };
        let RoundModel::Model { llm: again, .. } =
            models.for_round(Some(&ai(" claude-sonnet-5-5 ")))
        else {
            panic!("expected a model");
        };
        assert!(Arc::ptr_eq(&first, &again), "the same client is reused");
        assert_eq!(built.load(Ordering::SeqCst), 1);

        assert_eq!(
            played(models.for_round(Some(&ai("claude-haiku-5-5")))).0,
            "claude-haiku-5-5"
        );
        // The same name on another connection is another model.
        let local = Player::Ai(AiPlayer {
            model: "claude-haiku-5-5".to_owned(),
            connection: Connection::LocalOllama,
        });
        let RoundModel::Model { connection, .. } = models.for_round(Some(&local)) else {
            panic!("expected a model");
        };
        assert_eq!(connection, Connection::LocalOllama);
        assert_eq!(built.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_model_that_cannot_be_built_is_unavailable_for_its_round_only() {
        let (mut models, _) = fakes("claude-opus-5-5");
        let session = Player::Ai(AiPlayer {
            model: "claude-opus-5-5".to_owned(),
            connection: Connection::ClaudeCodeSession,
        });

        let unavailable = models.for_round(Some(&session));
        assert_eq!(unavailable.name(), "claude-opus-5-5");
        assert_eq!(
            unavailable.why_not().as_deref(),
            Some("the `claude_code_session` connection is not supported by the agents")
        );
        assert!(matches!(
            unavailable,
            RoundModel::Unavailable {
                source: Source::Round,
                ..
            }
        ));

        assert_eq!(
            played(models.for_round(None)).0,
            "claude-opus-5-5",
            "the next round is tried afresh"
        );
    }

    #[test]
    fn a_baseline_is_not_played_by_a_model() {
        let (mut models, built) = fakes("claude-opus-5-5");

        let random = models.for_round(Some(&Player::Random { seed: Some(3) }));
        let runbook = models.for_round(Some(&Player::Runbook));

        assert!(matches!(
            random,
            RoundModel::Baseline(Baseline::Random { seed: Some(3) })
        ));
        assert_eq!(random.name(), "random");
        assert!(random.why_not().unwrap().contains("random baseline"));
        assert!(matches!(runbook, RoundModel::Baseline(Baseline::Runbook)));
        assert_eq!(runbook.name(), "runbook");
        assert_eq!(built.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_fixed_model_plays_every_round() {
        let mut models = Models::from(FakeLlm::new("scripted"));

        assert_eq!(
            played(models.for_round(Some(&ai("claude-haiku-5-5")))),
            ("scripted".to_owned(), Source::Round)
        );
        assert_eq!(
            played(models.for_round(None)),
            ("scripted".to_owned(), Source::Configured)
        );
        assert!(format!("{models:?}").contains("fixed: true"));
    }

    #[test]
    fn the_models_of_the_process_are_selected_from_its_configuration() {
        let mut models = Models::select(
            AiPlayer::new("claude-opus-5-5"),
            LlmConfig::default().anthropic_api_key("sk-ant-test-0123456789"),
        );

        let RoundModel::Model { llm, .. } = models.for_round(Some(&ai("claude-fable-5-2"))) else {
            panic!("expected a model");
        };
        assert_eq!(llm.model(), "claude-fable-5-2");
        let unknown = models.for_round(Some(&ai("gpt-4")));
        assert!(matches!(
            unknown,
            RoundModel::Unavailable {
                error: SelectError::UnknownModel { .. },
                ..
            }
        ));
    }
}
