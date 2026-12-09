//! Red's agent: a model chooses the attack of each round.
//!
//! Red sees the fault catalogue of the round, the state of the cluster and
//! the history of its attacks (the briefing), and returns one attack with a
//! one-sentence justification. One of the tournament matchups plays it
//! against the model-driven Blue, another against the Blue runbook; the
//! random baseline ([`random_red`](crate::random_red)) is the control it is
//! compared with.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`RedAgent`] | The agent: a loop over the [`Referee`](crate::referee_client::Referee) and [`Llm`](crate::llm::Llm) traits |
//! | [`RedConfig`], [`Fallback`] | Its configuration: the prompt, the limits of its patience, what to do when the model fails |
//! | [`prompt::RedPromptVersion`] | The system prompt, versioned and frozen like Blue's |
//! | [`opening_message`] | The briefing, written for the model |
//! | [`submit_attack_tool`], [`read_attack`] | The tool the model answers with, and the checks of its answer |
//! | [`RedTurn`], [`RedOutcome`], [`RedFailure`] | What a turn did: the attack or the clean error, and what it cost |
//!
//! # A turn
//!
//! 1. Wait for Red's turn, then read the briefing.
//! 2. Open a conversation: the system prompt, the [`SUBMIT_ATTACK`] tool
//!    bounded by the briefing, and the briefing as the first message. A
//!    prompt version that [observes](prompt::RedPromptVersion::observes)
//!    (`red-v2` and later) also gets the six observation tools, and the
//!    first message says what Red has left to observe with ([`Scouting`]).
//! 3. While the model asks for observation calls and no attack, run them
//!    through the referee one after the other and hand the results back,
//!    each with what is left. A call of a tool Red does not have is answered
//!    without being sent (the referee would refuse it, and a refused call
//!    costs Red points), and so is every call once observing is over: Red's
//!    calls are spent, less than [`RedConfig::observation_reserve`] is left
//!    of the phase, or the model observed in
//!    [`RedConfig::max_observing_answers`] answers. Answers that observed
//!    do not count against [`RedConfig::max_model_calls`].
//! 4. Ask the model. Every call is recorded with the
//!    [`UsageReporter`](crate::usage::UsageReporter), and what the model
//!    wrote is sent to the referee as Red's text, which spectators read once
//!    the round is over.
//! 5. Check the answer: a call of [`SUBMIT_ATTACK`] whose input is an attack
//!    the briefing allows, with a one-sentence justification
//!    ([`read_attack`]). If it is not, tell the model what is wrong and ask
//!    again.
//! 6. Submit the attack with an idempotency key of its own. If the referee
//!    refuses it, hand the reason to the model and ask again.
//!
//! The model decides itself whether to call the tool: most models of the
//! roadmap reject a forced tool choice. The prompt asks for the call and the
//! loop checks that it was made.
//!
//! # When nothing valid comes out
//!
//! The agent never submits an attack outside the briefing and never panics.
//! Every way a turn can end is a [`RedOutcome`]:
//!
//! | What happens | What the agent does | [`RedFailure`] |
//! | --- | --- | --- |
//! | The catalogue allows nothing | Asks no model, submits nothing | `NothingAllowed` |
//! | The model answers without calling the tool | Says so in a user message and asks again | `InvalidAnswers` |
//! | It calls another tool, or the tool with an attack outside the briefing | Answers the call with every problem found and asks again | `InvalidAnswers` |
//! | The referee refuses the attack | Takes out what was refused, answers the call with the reason and asks again | `RefusedByReferee` |
//! | The answer is cut by the output limit | Asks again: the conversation is unchanged | `Truncated` |
//! | The call fails and may succeed if repeated (overload, network, unusable answer) | Asks again | `ModelFailed` |
//! | The call fails and would fail again (rejected request, quota, configuration) | Stops asking | `ModelFailed` |
//! | The model, or its provider, declines to answer | Stops asking: it would decline again | `ModelRefused` |
//! | The calls of the round are used up ([`RedConfig::max_model_calls`]) | Stops asking | the last of the above |
//! | Less than [`RedConfig::model_time_margin`] is left before the deadline of the phase | Does not ask again | `OutOfTime` |
//! | The referee says the round is over, or no longer waits for Red | Stops, sends nothing more for the round | `OutOfTurn` |
//! | The referee does not answer | Sends the same request again a few times, then stops: whether the attack was applied is unknown | `RefereeFailed` |
//! | The key is not Red's, or the referee rejects it | Stops the agent | none: a [`RedError`] |
//!
//! Every end of a turn is logged once, with the summary of the turn.
//!
//! # The fallback
//!
//! A turn that ends without an attack makes the attack phase time out, and
//! a timeout in that phase gives the round to Blue. That round measures
//! nothing: Blue did not play, and the results count it as won by Blue but
//! leave it out of every defence statistic. In two of the three matchups the
//! point of a round is to measure Blue, and on the Live screen a forfeit is
//! a round where nothing happens.
//!
//! So when the model fails for a reason that leaves something to submit
//! ([`RedFailure::allows_fallback`]), the agent falls back by default on the
//! random baseline's draw, among what the briefing allows and the referee
//! did not refuse ([`Fallback::Random`]). The round is then marked three
//! times: the attack carries [`FALLBACK_JUSTIFICATION`], which spectators
//! read and the results store; the [`RedTurn`] says
//! [`fallback_used`](RedTurn::fallback_used) with the model's failure; and
//! a WARN line is logged. An analysis of Red's choices leaves those rounds
//! out, and how often the model failed is counted, not hidden.
//!
//! [`Fallback::Off`] submits nothing instead, for runs that measure Red's
//! model alone, where a round it could not play must count as lost.
//!
//! # Time
//!
//! The attack phase is short (two minutes by default). The referee gives its
//! deadline on its own clock; the agent takes what is left and measures
//! what passes on its own. It does not start a model call with less than
//! [`RedConfig::model_time_margin`] left, so that the fallback still has
//! time, and it never cancels a call: the usage of a cancelled call would
//! be lost. An attack that arrives after the deadline is answered
//! `round_finished`, which ends the turn cleanly.
//!
//! # The text of the model
//!
//! What the model writes (its reasoning summary and any text before the
//! call) is sent to the referee in numbered chunks after each call, not
//! while it streams: spectators only read Red's text once the round is
//! over, and the attack does not wait for text being sent. A failure to send
//! text is logged and ignored, except `round_finished`, which ends the turn.

mod agent;
mod answer;
mod briefing;
pub mod prompt;
mod summary;

pub use agent::{
    Fallback, RedAgent, RedConfig, RedError, DEFAULT_FALLBACK_SEED, DEFAULT_MAX_MODEL_CALLS,
    DEFAULT_MAX_OBSERVING_ANSWERS, DEFAULT_MODEL_TIME_MARGIN, DEFAULT_OBSERVATION_RESERVE,
    FALLBACK_JUSTIFICATION,
};
pub use answer::{
    justification_problems, read_attack, submit_attack_tool, InvalidAnswer, ObservationClosed,
    Problem, ATTACK_FIELDS, MAX_JUSTIFICATION_CHARS, SUBMIT_ATTACK,
};
pub use briefing::{opening_message, Scouting};
pub use summary::{RedFailure, RedOutcome, RedTurn};
