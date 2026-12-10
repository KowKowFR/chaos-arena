//! From what plays a side to a model.
//!
//! The tournament configuration ([`TournamentConfig`]) says, for each side,
//! whether a model or the baseline of that side plays and, for a model, how
//! it is reached ([`Connection`]). [`select`] turns the choice of one side
//! and the configuration of the process ([`LlmConfig`]) into what the agents
//! process runs: a boxed [`Llm`] for a model, or the [`Baseline`] to run,
//! which is not a model and is built elsewhere.
//!
//! | Connection | Model identifier | Implementation | Needs |
//! | --- | --- | --- | --- |
//! | `api_credits` | one of the [`ClaudeModel`] identifiers | [`ClaudeLlm`] | [`ANTHROPIC_API_KEY`] |
//! | `local_ollama` | the name of a model of the Ollama server, e.g. `llama3.3` | [`OllamaLlm`] | an Ollama at [`OLLAMA_BASE_URL`] |
//! | `claude_code_session` | | none | not supported |
//!
//! Selecting sends nothing: a wrong key, or a model the Ollama server does
//! not have, shows on the first turn.
//!
//! The agents process learns the player of its side from the referee, in
//! the status of each round, and [`Models`](super::Models) builds its model
//! with [`model_for`] round by round.

use std::fmt;

use ::claude::{Client, DEFAULT_BASE_URL};
use common::read_api::{AiPlayer, BluePlayer, Connection, RedPlayer, TournamentConfig};
use common::Side;

use super::claude_llm::{ClaudeLlm, ClaudeModel, ClaudeOptions};
use super::error::{LlmError, LlmErrorKind};
use super::ollama::{OllamaLlm, OllamaOptions, DEFAULT_OLLAMA_BASE_URL};
use super::Llm;

/// Environment variable that holds the key of the Claude API.
pub const ANTHROPIC_API_KEY: &str = "ANTHROPIC_API_KEY";
/// Environment variable that replaces the origin of the Claude API.
pub const ANTHROPIC_BASE_URL: &str = "ANTHROPIC_BASE_URL";
/// Environment variable that says where the Ollama server listens.
pub const OLLAMA_BASE_URL: &str = "OLLAMA_BASE_URL";

/// A rule-based player. It is not a model: nothing in this module builds
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Baseline {
    /// Red's baseline: an allowed fault drawn at random.
    Random {
        /// Seed of the draw, when the configuration fixes one.
        seed: Option<u32>,
    },
    /// Blue's baseline: a script with fixed rules.
    Runbook,
}

/// What [`select`] found behind the player of a side.
#[derive(Debug)]
pub enum Selected {
    /// A model, ready to be asked.
    Model(Box<dyn Llm>),
    /// A baseline: no model plays this side.
    Baseline(Baseline),
}

/// The API key. Never printed: `Debug` shows a placeholder.
#[derive(Clone, PartialEq, Eq)]
struct ApiKey(String);

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// What the process knows about the model providers: where they are, how to
/// authenticate, and the settings of the models it runs.
///
/// The binary reads it once with [`LlmConfig::from_env`]. The API key is
/// never logged and never part of `Debug` output or of an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmConfig {
    anthropic_api_key: Option<ApiKey>,
    anthropic_base_url: String,
    ollama_base_url: String,
    claude_options: ClaudeOptions,
    ollama_options: OllamaOptions,
}

impl Default for LlmConfig {
    /// No key, the public origin of the Claude API, an Ollama on its default
    /// local port, and the default options of both.
    fn default() -> Self {
        Self {
            anthropic_api_key: None,
            anthropic_base_url: DEFAULT_BASE_URL.to_owned(),
            ollama_base_url: DEFAULT_OLLAMA_BASE_URL.to_owned(),
            claude_options: ClaudeOptions::default(),
            ollama_options: OllamaOptions::default(),
        }
    }
}

impl LlmConfig {
    /// Reads [`ANTHROPIC_API_KEY`], [`ANTHROPIC_BASE_URL`] and
    /// [`OLLAMA_BASE_URL`] from the environment of the process. A variable
    /// that is unset, blank or not Unicode leaves the default.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// [`LlmConfig::from_env`] with the variables looked up by `lookup`.
    #[must_use]
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let set = |name: &str| {
            lookup(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let defaults = Self::default();
        Self {
            anthropic_api_key: set(ANTHROPIC_API_KEY).map(ApiKey),
            anthropic_base_url: set(ANTHROPIC_BASE_URL).unwrap_or(defaults.anthropic_base_url),
            ollama_base_url: set(OLLAMA_BASE_URL).unwrap_or(defaults.ollama_base_url),
            ..defaults
        }
    }

    /// Sets the key of the Claude API.
    #[must_use]
    pub fn anthropic_api_key(mut self, key: impl Into<String>) -> Self {
        self.anthropic_api_key = Some(ApiKey(key.into()));
        self
    }

    /// Sets the origin of the Claude API.
    #[must_use]
    pub fn anthropic_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.anthropic_base_url = base_url.into();
        self
    }

    /// Sets where the Ollama server listens.
    #[must_use]
    pub fn ollama_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.ollama_base_url = base_url.into();
        self
    }

    /// Sets the options of every Claude model selected with this
    /// configuration.
    #[must_use]
    pub fn claude_options(mut self, options: ClaudeOptions) -> Self {
        self.claude_options = options;
        self
    }

    /// Sets the options of every Ollama model selected with this
    /// configuration.
    #[must_use]
    pub fn ollama_options(mut self, options: OllamaOptions) -> Self {
        self.ollama_options = options;
        self
    }

    /// Whether a key of the Claude API is configured.
    #[must_use]
    pub fn has_anthropic_api_key(&self) -> bool {
        self.anthropic_api_key.is_some()
    }

    /// A client of the Claude API with the configured origin and key;
    /// `None` without a key.
    ///
    /// # Errors
    ///
    /// The client cannot be built: the origin is not a URL, or the key
    /// cannot be sent as a header. The error never shows the key.
    pub fn claude_client(&self) -> Option<Result<Client, ::claude::Error>> {
        let key = self.anthropic_api_key.as_ref()?;
        Some(Client::new(
            self.anthropic_base_url.as_str(),
            key.0.as_str(),
        ))
    }
}

/// Why the player of a side could not be turned into a model.
#[derive(Debug, thiserror::Error)]
pub enum SelectError {
    /// The model identifier is blank.
    #[error("the model identifier is blank")]
    BlankModel,

    /// The model is not one the connection offers.
    #[error(
        "`{model}` is not a model of the `{connection}` connection (its models: {})",
        ClaudeModel::ALL.map(ClaudeModel::id).join(", ")
    )]
    UnknownModel {
        /// The identifier that was asked for.
        model: String,
        /// The connection it was asked on.
        connection: Connection,
    },

    /// The side plays on the Claude API and the process has no key.
    #[error("`{model}` needs the key of the Claude API: set {ANTHROPIC_API_KEY}")]
    MissingApiKey {
        /// The model that was asked for.
        model: String,
    },

    /// No model can be reached through this connection.
    #[error("the `{connection}` connection is not supported by the agents")]
    UnsupportedConnection {
        /// The connection that was asked for.
        connection: Connection,
    },

    /// The client of the provider could not be built from the configuration
    /// of the process: a base URL that is not a URL, a key that cannot be
    /// sent as a header.
    #[error("cannot build the client of the `{connection}` connection")]
    Client {
        /// The connection the client is for.
        connection: Connection,
        /// What is wrong with the configuration.
        #[source]
        source: LlmError,
    },
}

/// What plays `side` in `tournament`: its model, or its baseline.
pub fn select(
    tournament: &TournamentConfig,
    side: Side,
    config: &LlmConfig,
) -> Result<Selected, SelectError> {
    match side {
        Side::Red => select_red(&tournament.red, config),
        Side::Blue => select_blue(&tournament.blue, config),
    }
}

/// What plays Red: its model, or the random baseline.
pub fn select_red(player: &RedPlayer, config: &LlmConfig) -> Result<Selected, SelectError> {
    match player {
        RedPlayer::Ai(ai) => model_for(ai, config).map(Selected::Model),
        RedPlayer::Random { seed } => Ok(Selected::Baseline(Baseline::Random { seed: *seed })),
    }
}

/// What plays Blue: its model, or the runbook baseline.
pub fn select_blue(player: &BluePlayer, config: &LlmConfig) -> Result<Selected, SelectError> {
    match player {
        BluePlayer::Ai(ai) => model_for(ai, config).map(Selected::Model),
        BluePlayer::Runbook => Ok(Selected::Baseline(Baseline::Runbook)),
    }
}

/// The model of a side played by a model; the table of the
/// [module documentation](self) says what each connection needs.
pub fn model_for(player: &AiPlayer, config: &LlmConfig) -> Result<Box<dyn Llm>, SelectError> {
    let model = player.model.trim();
    if model.is_empty() {
        return Err(SelectError::BlankModel);
    }
    let connection = player.connection;
    let client_error = |source| SelectError::Client { connection, source };

    match connection {
        Connection::ApiCredits => {
            let known = ClaudeModel::from_id(model).ok_or_else(|| SelectError::UnknownModel {
                model: model.to_owned(),
                connection,
            })?;
            let key =
                config
                    .anthropic_api_key
                    .as_ref()
                    .ok_or_else(|| SelectError::MissingApiKey {
                        model: model.to_owned(),
                    })?;
            let client = Client::new(config.anthropic_base_url.as_str(), key.0.as_str()).map_err(
                |error| {
                    client_error(
                        LlmError::new(LlmErrorKind::Config, error.to_string()).with_source(error),
                    )
                },
            )?;
            Ok(Box::new(
                ClaudeLlm::new(client, known).with_options(config.claude_options),
            ))
        }
        Connection::LocalOllama => {
            let llm =
                OllamaLlm::with_options(&config.ollama_base_url, model, config.ollama_options)
                    .map_err(client_error)?;
            Ok(Box::new(llm))
        }
        Connection::ClaudeCodeSession => Err(SelectError::UnsupportedConnection { connection }),
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::*;

    const KEY: &str = "sk-ant-test-0123456789";

    fn with_key() -> LlmConfig {
        LlmConfig::default().anthropic_api_key(KEY)
    }

    fn on(connection: Connection, model: &str) -> AiPlayer {
        AiPlayer {
            model: model.to_owned(),
            connection,
        }
    }

    fn model(selected: Result<Selected, SelectError>) -> Box<dyn Llm> {
        match selected {
            Ok(Selected::Model(llm)) => llm,
            other => panic!("expected a model, got {other:?}"),
        }
    }

    fn baseline(selected: Result<Selected, SelectError>) -> Baseline {
        match selected {
            Ok(Selected::Baseline(baseline)) => baseline,
            other => panic!("expected a baseline, got {other:?}"),
        }
    }

    #[test]
    fn each_model_of_the_roadmap_is_selected_on_the_api_credits() {
        for id in [
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            "claude-fable-5-2",
        ] {
            let llm = model_for(&AiPlayer::new(id), &with_key()).unwrap();

            assert_eq!(llm.model(), id);
            assert!(format!("{llm:?}").contains("ClaudeLlm"), "{llm:?}");
        }
    }

    #[test]
    fn each_side_gets_the_model_of_the_tournament_configuration() {
        let tournament = TournamentConfig::default();

        let red = model(select(&tournament, Side::Red, &with_key()));
        let blue = model(select(&tournament, Side::Blue, &with_key()));

        assert_eq!(red.model(), TournamentConfig::DEFAULT_RED_MODEL);
        assert_eq!(blue.model(), TournamentConfig::DEFAULT_BLUE_MODEL);
    }

    #[test]
    fn a_side_can_play_a_local_model_against_a_baseline() {
        let tournament = TournamentConfig::new(
            RedPlayer::Random { seed: Some(7) },
            BluePlayer::Ai(on(Connection::LocalOllama, "llama3.3")),
        );
        // A local model and a baseline need no key.
        let config = LlmConfig::default();

        let red = baseline(select(&tournament, Side::Red, &config));
        let blue = model(select(&tournament, Side::Blue, &config));

        assert_eq!(red, Baseline::Random { seed: Some(7) });
        assert_eq!(blue.model(), "llama3.3");
        assert!(format!("{blue:?}").contains("OllamaLlm"), "{blue:?}");
    }

    #[test]
    fn a_local_model_is_whatever_the_ollama_server_calls_it() {
        for name in [
            "llama3.3",
            "qwen3:8b",
            "library/gemma4:latest",
            "claude-opus-5-5",
        ] {
            let llm = model_for(&on(Connection::LocalOllama, name), &LlmConfig::default()).unwrap();
            assert_eq!(llm.model(), name);
        }
        let padded = model_for(
            &on(Connection::LocalOllama, " qwen3 "),
            &LlmConfig::default(),
        );
        assert_eq!(padded.unwrap().model(), "qwen3");
    }

    #[test]
    fn baselines_are_named_and_not_built() {
        let config = LlmConfig::default();

        assert_eq!(
            baseline(select_red(&RedPlayer::Random { seed: Some(42) }, &config)),
            Baseline::Random { seed: Some(42) }
        );
        assert_eq!(
            baseline(select_red(&RedPlayer::Random { seed: None }, &config)),
            Baseline::Random { seed: None }
        );
        assert_eq!(
            baseline(select_blue(&BluePlayer::Runbook, &config)),
            Baseline::Runbook
        );
        let tournament = TournamentConfig::new(
            RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5")),
            BluePlayer::Runbook,
        );
        assert_eq!(
            baseline(select(&tournament, Side::Blue, &with_key())),
            Baseline::Runbook
        );
    }

    #[test]
    fn an_unknown_model_is_refused_with_the_known_ones() {
        for id in [
            "llama3.3",
            "ollama",
            "CLAUDE-OPUS-5-5",
            "claude-",
            "claude-opus 6",
        ] {
            let error = model_for(&AiPlayer::new(id), &with_key()).unwrap_err();
            assert!(
                matches!(
                    &error,
                    SelectError::UnknownModel { model, connection: Connection::ApiCredits }
                        if model == id
                ),
                "{error:?}"
            );
            let message = error.to_string();
            assert!(message.contains(id), "{message}");
            assert!(message.contains("`api_credits`"), "{message}");
            assert!(
                message.contains(
                    "claude-opus-5-5, claude-sonnet-5-5, claude-haiku-5-5, claude-fable-5-2"
                ),
                "{message}"
            );
        }
    }

    #[test]
    fn a_blank_model_is_refused_on_every_connection() {
        for connection in Connection::ALL {
            let error = model_for(&on(connection, "  "), &with_key()).unwrap_err();
            assert!(matches!(error, SelectError::BlankModel), "{error:?}");
            assert_eq!(error.to_string(), "the model identifier is blank");
        }
    }

    #[test]
    fn a_claude_model_without_a_key_is_refused_and_names_the_variable() {
        let error =
            model_for(&AiPlayer::new("claude-haiku-5-5"), &LlmConfig::default()).unwrap_err();

        assert!(
            matches!(&error, SelectError::MissingApiKey { model } if model == "claude-haiku-5-5"),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "`claude-haiku-5-5` needs the key of the Claude API: set ANTHROPIC_API_KEY"
        );

        // An unknown model is reported before the missing key.
        let error = model_for(&AiPlayer::new("nope"), &LlmConfig::default()).unwrap_err();
        assert!(
            matches!(error, SelectError::UnknownModel { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn the_session_connection_is_not_supported() {
        let player = on(Connection::ClaudeCodeSession, "claude-opus-5-5");
        let error = model_for(&player, &with_key()).unwrap_err();

        assert!(
            matches!(
                error,
                SelectError::UnsupportedConnection {
                    connection: Connection::ClaudeCodeSession
                }
            ),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "the `claude_code_session` connection is not supported by the agents"
        );
    }

    #[test]
    fn a_configuration_no_client_can_be_built_from_is_refused_without_the_key() {
        let bad_url = with_key().anthropic_base_url("not a url");
        let error = model_for(&AiPlayer::new("claude-opus-5-5"), &bad_url).unwrap_err();
        let SelectError::Client { connection, source } = &error else {
            panic!("expected a client error, got {error:?}");
        };
        assert_eq!(*connection, Connection::ApiCredits);
        assert_eq!(source.kind(), LlmErrorKind::Config);
        assert!(error.source().is_some());

        let bad_key = LlmConfig::default().anthropic_api_key("line\nbreak-secret");
        let error = model_for(&AiPlayer::new("claude-opus-5-5"), &bad_key).unwrap_err();
        let shown = format!("{error} {error:?}");
        assert!(matches!(error, SelectError::Client { .. }), "{shown}");
        assert!(!shown.contains("break-secret"), "{shown}");

        let bad_ollama = LlmConfig::default().ollama_base_url("ftp://localhost");
        let error = model_for(&on(Connection::LocalOllama, "qwen3"), &bad_ollama).unwrap_err();
        assert!(
            matches!(
                error,
                SelectError::Client {
                    connection: Connection::LocalOllama,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn the_configuration_is_read_from_the_environment_variables() {
        let config = LlmConfig::from_lookup(|name| match name {
            "ANTHROPIC_API_KEY" => Some(format!("  {KEY}\n")),
            "ANTHROPIC_BASE_URL" => Some("http://127.0.0.1:9000".to_owned()),
            "OLLAMA_BASE_URL" => Some("http://ollama.local:11434".to_owned()),
            _ => None,
        });

        assert_eq!(
            config,
            LlmConfig::default()
                .anthropic_api_key(KEY)
                .anthropic_base_url("http://127.0.0.1:9000")
                .ollama_base_url("http://ollama.local:11434")
        );
        assert!(config.has_anthropic_api_key());
    }

    #[test]
    fn a_claude_client_needs_a_key_and_a_valid_origin() {
        assert!(LlmConfig::default().claude_client().is_none());
        assert!(with_key().claude_client().unwrap().is_ok());

        let bad_origin = with_key().anthropic_base_url("ftp://example.invalid");
        let error = bad_origin.claude_client().unwrap().unwrap_err();
        assert!(!error.to_string().contains(KEY));
    }

    #[test]
    fn unset_or_blank_variables_leave_the_defaults() {
        let unset = LlmConfig::from_lookup(|_| None);
        assert_eq!(unset, LlmConfig::default());
        assert!(!unset.has_anthropic_api_key());
        assert_eq!(unset.anthropic_base_url, "https://api.anthropic.com");
        assert_eq!(unset.ollama_base_url, "http://localhost:11434");
        assert_eq!(unset.claude_options, ClaudeOptions::default());
        assert_eq!(unset.ollama_options, OllamaOptions::default());

        let blank = LlmConfig::from_lookup(|_| Some("   ".to_owned()));
        assert_eq!(blank, LlmConfig::default());
    }

    #[test]
    fn the_options_are_kept_for_the_models_to_come() {
        let claude = ClaudeOptions {
            max_tokens: 4096,
            ..ClaudeOptions::default()
        };
        let ollama = OllamaOptions {
            context_tokens: Some(16_384),
            ..OllamaOptions::default()
        };

        let config = LlmConfig::default()
            .claude_options(claude)
            .ollama_options(ollama);

        assert_eq!(config.claude_options, claude);
        assert_eq!(config.ollama_options, ollama);
    }

    #[test]
    fn the_key_is_never_printed() {
        let config = with_key();
        let shown = format!("{config:?}");

        assert!(!shown.contains(KEY), "{shown}");
        assert!(shown.contains("<redacted>"), "{shown}");

        let llm = model_for(&AiPlayer::new("claude-opus-5-5"), &config).unwrap();
        assert!(!format!("{llm:?}").contains(KEY));
    }
}
