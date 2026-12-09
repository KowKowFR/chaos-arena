//! The Blue agent: the loop that plays Blue's rounds with a model.
//!
//! In each round the agent waits for its turn, gives the model its system
//! prompt, its tools and a message that opens the round, then goes turn
//! after turn: the model reasons and asks for tools, the referee runs them,
//! the results go back to the model, until the round is over for Blue. What
//! the model writes reaches the spectators as it is written. The next round
//! starts over with a new conversation.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`BlueAgent`] | The agent: a model, a referee client and a usage reporter, and the loop over them |
//! | [`BlueConfig`] | Its configuration: the prompt and the limits of a round |
//! | [`RoundSummary`], [`RoundEnd`] | What a round came to, and why it ended |
//! | [`blue_tools`] | The definitions of the tools the model is given |
//!
//! ```
//! use agents::blue_loop::{BlueAgent, BlueConfig, RoundEnd};
//! use agents::blue_prompt::BluePromptInput;
//! use agents::llm::fake::{FakeLlm, ScriptedTurn};
//! use agents::referee_client::fake::FakeReferee;
//! use agents::usage::{PriceTable, ReporterOptions, UsageReporter};
//! use common::{Attack, FaultKind, Service, Side, ToolName};
//! use serde_json::json;
//! use std::time::Duration;
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let referee = FakeReferee::new();
//! referee.start_round_with_fault(Attack {
//!     kind: FaultKind::ScaleToZero,
//!     target: Service::Notifier,
//!     intensity: None,
//!     justification: "Scripted.".to_owned(),
//!     second: None,
//! });
//! referee.set_tool_output(ToolName::Pods, "gateway 1/1 Running\ntasks 1/1 Running");
//! let model = FakeLlm::new("claude-opus-5-5");
//! model.script([
//!     ScriptedTurn::tool_call("pods", json!({})).reasoning("Which pods run?"),
//!     ScriptedTurn::tool_call("declare", json!({"service": "notifier", "kind": "scale_to_zero"}))
//!         .reasoning("No notifier pod at all."),
//!     ScriptedTurn::answer("The notifier was scaled to zero."),
//! ]);
//!
//! let usage = UsageReporter::start(referee.client(Side::Blue), PriceTable::built_in(), ReporterOptions::default())?;
//! let config = BlueConfig::new(BluePromptInput {
//!     round_time_limit: Duration::from_secs(300),
//!     error_rate_threshold: 0.01,
//!     latency_p95_threshold: Duration::from_millis(150),
//!     service_latency_series: "slo:service_latency_p95:30s".to_owned(),
//!     scoring_table: "The referee scores detection, diagnosis and recovery.".to_owned(),
//! });
//! let mut blue = BlueAgent::new(model, referee.client(Side::Blue), usage, config)?;
//!
//! let round = blue.play_next_round().await?;
//! assert_eq!(round.end, RoundEnd::Solved);
//! assert_eq!(round.turns, 3);
//! assert_eq!(referee.text(Side::Blue), "Which pods run?\nNo notifier pod at all.\nThe notifier was scaled to zero.");
//! referee.assert_no_violations();
//! # Ok(())
//! # }
//! ```
//!
//! # A round
//!
//! - **The opening message** gives the number of the round, the budget the
//!   referee reports and the time left before the deadline of the phase,
//!   and nothing about the attack, which Blue never receives. The system
//!   prompt ([`crate::blue_prompt`]) is rendered once, when the agent is
//!   built, and the tool definitions ([`blue_tools`]) are built once: both
//!   are the same bytes on every request of every round, so that the first
//!   request of a round can read them from the prompt cache. What changes
//!   from one request to the next (the budget, the time left) is in the
//!   messages, after them. See
//!   [`ClaudeOptions::prompt_cache`](crate::llm::ClaudeOptions::prompt_cache).
//! - **Every tool call goes to the referee's tools endpoint**, `declare`
//!   included, exactly as the model wrote it: the referee is the one that
//!   records and refuses an unknown tool or malformed arguments, and the
//!   contract routes a model's declaration there for that reason.
//!   [`Referee::submit_diagnosis`] is for code that holds a typed
//!   diagnosis, which the loop never does. Each call gets an idempotency
//!   key drawn once and sent with every attempt.
//! - **The calls of one turn run one after the other**, in the model's
//!   order: the referee rules on each against the budget the previous one
//!   left, and a call that ends the round must not be followed by another.
//!   At most [`BlueConfig::max_calls_per_turn`] run; the others are
//!   answered "not run" and cost nothing.
//! - **Each result goes back as text**: the output of the tool, or the
//!   referee's refusal and its reason as an error result the model can
//!   learn from, then one line with what is left of the budget and of the
//!   time. A call whose quota the referee already said was spent is not
//!   sent: the loop answers it with the refusal the referee would give.
//! - **The model's text goes live** as it arrives, batched, through a pump
//!   that runs beside the round (see `live.rs`). A failure to send text
//!   never stops the round.
//! - **Usage is recorded after every model call**, exactly once, with
//!   [`UsageReporter::record_turn`]; a call cancelled at the deadline is
//!   recorded without token counts.
//!
//! # When the round ends for Blue
//!
//! | Event | [`RoundEnd`] | What the loop does |
//! | --- | --- | --- |
//! | A declaration is graded `correct` | `Solved` | Answers the calls of the turn, those after the declaration "not run", and asks the model for its closing words (one turn, no tool runs) |
//! | The referee reports the call budget spent | `CallsExhausted` | The same |
//! | The referee reports the declarations spent | `AttemptsExhausted` | The same |
//! | The deadline of the phase passes | `TimedOut` | Cancels the model call or the request in flight, sends nothing more |
//! | The referee answers `round_finished`, to a call or to text | `RoundFinished` | Sends nothing more for the round |
//! | Before a model call that is not the first of the round, the referee's status shows the round finished: the operator stopped the tournament, or the round ended while a tool ran | `RoundFinished` | Asks the model nothing more, sends nothing more |
//! | The referee answers `wrong_phase` | `PhaseChanged` | Sends no more calls |
//! | The model ends its turn without a `correct` declaration | | Reminds it once that the round is on and that only `declare` counts |
//! | It ends its turn again | `GaveUp` | Stops |
//! | The answer is cut by a limit | `Truncated` | Stops: nothing of a cut answer is used |
//! | The provider declines to answer | `Refused` | Stops: asking again is refused again |
//! | A model call fails and another attempt can clear it | | Asks again after a pause, at most [`BlueConfig::model_retries`] times per round, and tells the spectators when text was already shown |
//! | A model call fails otherwise | `ModelFailed` | Stops |
//! | The referee does not answer a call | | Sends it again with the same key, at most [`BlueConfig::resend_limit`] times, then `RefereeFailed` |
//! | The model made [`BlueConfig::max_turns`] calls | `TurnLimit` | Stops |
//! | The round's player is the runbook | what the runbook came to: `Solved`, `RunbookUnsolved`, `RoundFinished` or `RefereeFailed` | Plays the round with the [runbook](crate::runbook::play_round) instead of a model: no model call, no usage |
//! | The model the round names cannot be used here (a connection the agents do not serve, an unknown model, no key) | `NoModel` | Asks no model and sends nothing: the round times out, and the next round is tried afresh |
//! | The referee rejects the key, or the model is unusable (client misconfigured, key, permission or model rejected, credits spent) | | [`BlueAgent::play_next_round`] returns a [`BlueError`]: every round would fail the same way |
//!
//! After any end the agent sends nothing more for the round but usage
//! records, which the referee accepts after the round too, and waits for
//! its next turn.
//!
//! # The model of each round
//!
//! The referee names the player of Blue in each round's status. The agent
//! plays the round with that model, or with its configured one when the
//! referee names none ([`Models`]), and logs which. The model of the
//! previous round is reused while it is the same, so the prompt cache
//! carries over from round to round; another model starts a cache of its
//! own.
//!
//! # What is not here
//!
//! The process, which reads the configuration, builds the model and the
//! clients and runs [`BlueAgent::run`]: [`crate::process`] (M4-13). The
//! values of the prompt's placeholders come with its configuration; the
//! agent API serves none of them yet (`docs/agent-api.md`, open point 2).
//!
//! [`Referee::submit_diagnosis`]: crate::referee_client::Referee::submit_diagnosis

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use common::agent_api::{CurrentRound, Cursor, RoundStatus};
use common::{Side, Timestamp};
use thiserror::Error;
use tokio::time::Instant;
use tracing::{error, info, warn};

mod config;
mod live;
mod messages;
mod round;
mod summary;
#[cfg(test)]
mod tests;
mod tools;

pub use config::{
    BlueConfig, DEFAULT_MAX_CALLS_PER_TURN, DEFAULT_MAX_CHUNK_CHARS, DEFAULT_MAX_TURNS,
    DEFAULT_MODEL_RETRIES, DEFAULT_RESEND_LIMIT,
};
pub use live::{TextStats, TEXT_FLUSH_TIMEOUT, TEXT_INTERVAL};
pub use summary::{CallStats, RefusedCall, RoundEnd, RoundSummary};
pub use tools::{blue_tools, observation_tools};

use self::live::Live;
use self::round::{Failure, Play};
use crate::blue_prompt::BluePromptError;
use crate::llm::{Baseline, Llm, LlmError, Models, RoundModel, ToolDefinition};
use crate::referee_client::{wait_for_turn, Referee, RefereeError};
use crate::runbook;
use crate::usage::UsageReporter;

/// The pause before the referee is asked again whose turn it is, after it
/// could not answer. It doubles each time, up to [`MAX_WAIT_PAUSE`].
const WAIT_PAUSE: Duration = Duration::from_secs(2);

/// The longest pause before the referee is asked again whose turn it is.
const MAX_WAIT_PAUSE: Duration = Duration::from_secs(30);

/// Why the Blue agent cannot play. Nothing here is fixed by waiting: the
/// process is misconfigured, or its model cannot be used until someone
/// acts.
#[derive(Debug, Error)]
pub enum BlueError {
    /// The system prompt cannot be rendered from the configuration.
    #[error("the system prompt of the Blue agent cannot be rendered")]
    Prompt(#[source] BluePromptError),
    /// The key the referee client holds is not Blue's.
    #[error("the referee knows this key as {side}'s, and the Blue agent plays blue")]
    NotBlue {
        /// The side the referee derived from the key.
        side: Side,
    },
    /// The referee rejected the key, or the client cannot send anything.
    #[error("the Blue agent cannot talk to the referee")]
    Referee(#[source] RefereeError),
    /// The model cannot be used: its client is misconfigured, the provider
    /// rejected the key, the permission or the model, or the credits are
    /// spent.
    #[error("the model of the Blue agent cannot play")]
    Model(#[source] LlmError),
}

/// The Blue agent: plays every round of Blue with a model, through the
/// referee. See the [module documentation](self).
///
/// It holds the model, the referee client (with Blue's key), the usage
/// reporter (whose referee client must hold Blue's key too: the records go
/// out with it) and the configuration. Between two rounds it keeps nothing
/// but the cursor of the last turn it played.
pub struct BlueAgent<L, R> {
    models: Models<L>,
    /// What plays the round being played, as the logs name it.
    playing: String,
    referee: R,
    usage: UsageReporter,
    config: BlueConfig,
    /// The system prompt, rendered once.
    system: String,
    /// The tool definitions, built once.
    tools: Vec<ToolDefinition>,
    /// The cursor of the last turn played, so that none is played twice.
    after: Option<Cursor>,
}

impl<L: Llm, R> fmt::Debug for BlueAgent<L, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlueAgent")
            .field("model", &self.playing)
            .field("prompt", &self.config.prompt)
            .field("after", &self.after)
            .finish_non_exhaustive()
    }
}

impl<L: Llm, R: Referee> BlueAgent<L, R> {
    /// An agent that plays each round with the model `models` gives for it
    /// (a single model converts into [`Models`]), through `referee`, and
    /// reports the usage of its model calls to `usage`.
    ///
    /// # Errors
    ///
    /// [`BlueError::Prompt`] when the values of the prompt's placeholders
    /// cannot be written into it.
    pub fn new(
        models: impl Into<Models<L>>,
        referee: R,
        usage: UsageReporter,
        config: BlueConfig,
    ) -> Result<Self, BlueError> {
        let system = config
            .prompt
            .render(&config.prompt_input)
            .map_err(BlueError::Prompt)?;
        let models = models.into();
        Ok(Self {
            playing: models.configured().model.clone(),
            models,
            referee,
            usage,
            config,
            system,
            tools: blue_tools(),
            after: None,
        })
    }

    /// The configuration the agent was built with.
    #[must_use]
    pub fn config(&self) -> &BlueConfig {
        &self.config
    }

    /// The system prompt the model is given, the same in every round.
    #[must_use]
    pub fn system_prompt(&self) -> &str {
        &self.system
    }

    /// The tools the model is given, the same in every round.
    #[must_use]
    pub fn tools(&self) -> &[ToolDefinition] {
        &self.tools
    }

    /// Plays every round of Blue until something cannot be fixed by
    /// waiting, and returns it.
    ///
    /// It never returns otherwise: stop the agent by dropping the future.
    /// Dropping it at any point is safe; a new agent takes over from the
    /// state of the referee, with what is left of the budget.
    pub async fn run(mut self) -> BlueError {
        info!(
            configured_model = %self.models.configured().model,
            configured_connection = %self.models.configured().connection,
            prompt = %self.config.prompt,
            "Blue agent started"
        );
        loop {
            if let Err(error) = self.play_next_round().await {
                error!(error = %error, "the Blue agent stops");
                return error;
            }
        }
    }

    /// Waits for the next turn of Blue, plays the round, and says what it
    /// came to.
    ///
    /// # Errors
    ///
    /// When the agent cannot play any round: see [`BlueError`].
    pub async fn play_next_round(&mut self) -> Result<RoundSummary, BlueError> {
        loop {
            let current = self.wait_for_blue().await?;
            // Marked as played before it is: whatever happens in the round,
            // this agent does not play it a second time.
            self.after = Some(current.cursor);
            if let Some(status) = current.status {
                let model = self.models.for_round(status.player.as_ref());
                self.playing = model.name();
                return match model {
                    RoundModel::Model {
                        llm,
                        connection,
                        source,
                    } => {
                        info!(
                            round = %status.round.id,
                            number = status.round.number,
                            model = llm.model(),
                            connection = %connection,
                            source = %source,
                            "Blue plays the round with this model"
                        );
                        self.play(&llm, status, current.now).await
                    }
                    RoundModel::Baseline(Baseline::Runbook) => {
                        self.play_runbook(&status, current.now).await
                    }
                    other => Ok(self.without_model(&status, &other)),
                };
            }
        }
    }

    /// Waits until the referee waits for Blue. A referee that cannot be
    /// reached is asked again, with a pause, for as long as it takes.
    async fn wait_for_blue(&self) -> Result<CurrentRound, BlueError> {
        let mut pause = WAIT_PAUSE;
        loop {
            match wait_for_turn(&self.referee, self.after.clone(), self.config.poll).await {
                Ok(current) if current.side != Side::Blue => {
                    return Err(BlueError::NotBlue { side: current.side });
                }
                Ok(current) => return Ok(current),
                Err(error) if Failure::of(&error) == Failure::Fatal => {
                    return Err(BlueError::Referee(error));
                }
                Err(error) => {
                    warn!(
                        error = %error,
                        pause_ms = u64::try_from(pause.as_millis()).unwrap_or(u64::MAX),
                        "Blue could not ask the referee whose turn it is; asking again"
                    );
                    tokio::time::sleep(pause).await;
                    pause = pause.saturating_mul(2).min(MAX_WAIT_PAUSE);
                }
            }
        }
    }

    /// A round no model plays: nothing is asked and nothing is sent, the
    /// round times out for Blue. Logged at ERROR with the reason, once per
    /// round, and the agent goes on with the next round.
    fn without_model(&self, status: &RoundStatus, model: &RoundModel<L>) -> RoundSummary {
        let reason = model.why_not().unwrap_or_default();
        error!(
            round = %status.round.id,
            number = status.round.number,
            model = %self.playing,
            reason = %reason,
            "Blue's model cannot play this round; check the players of the tournament against \
             what the agents serve"
        );
        RoundSummary::without_model(
            status,
            self.playing.clone(),
            self.config.prompt,
            RoundEnd::NoModel { reason },
        )
    }

    /// Plays one round with the runbook baseline instead of a model: the
    /// round's player is the runbook. No model call, no usage record.
    async fn play_runbook(
        &self,
        status: &RoundStatus,
        now: Timestamp,
    ) -> Result<RoundSummary, BlueError> {
        info!(
            round = %status.round.id,
            number = status.round.number,
            "Blue plays the round with the runbook"
        );
        let started = Instant::now();
        let turn = runbook::play_round(&self.referee, &self.config.runbook, status, now)
            .await
            .map_err(BlueError::Referee)?;
        Ok(RoundSummary::of_runbook(
            status,
            self.config.prompt,
            &turn,
            started.elapsed(),
        ))
    }

    /// Plays one round with `llm`, its text going out beside it.
    async fn play(
        &self,
        llm: &Arc<L>,
        status: RoundStatus,
        now: Timestamp,
    ) -> Result<RoundSummary, BlueError> {
        let started = Instant::now();
        let deadline = round::deadline(
            &status,
            now,
            self.config.prompt_input.round_time_limit,
            started,
        );
        let budget = status.budget;
        let resumed = budget.calls.used > 0 || budget.actions.used > 0 || budget.diagnoses.used > 0;
        let live = if resumed {
            Live::resumed()
        } else {
            Live::default()
        };

        let mut play = Play::new(self, &**llm, &live, &status, started, deadline);
        let work = async {
            let end = play.play(&status).await;
            let finished = Instant::now();
            live.close(finished + TEXT_FLUSH_TIMEOUT);
            (end, finished)
        };
        let text = live::pump(
            &live,
            &self.referee,
            status.round.id,
            self.config.chunk_chars(),
        );
        let ((end, finished), text) = tokio::join!(work, text);
        let summary = play.summary(end?, text, finished);

        info!(
            round = %summary.round,
            number = summary.round_number,
            model = %summary.model,
            end = %summary.end,
            outcome = ?summary.outcome(),
            calls = summary.calls.requested,
            refused = summary.calls.refused,
            turns = summary.turns,
            tokens = summary.tokens.total(),
            cost_micro_usd = summary.cost_micro_usd,
            duration_ms = u64::try_from(summary.duration.as_millis()).unwrap_or(u64::MAX),
            "Blue's round is over"
        );
        Ok(summary)
    }
}
