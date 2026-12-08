//! A scripted model for tests.
//!
//! [`FakeLlm`] plays the model's side of a conversation without a network:
//! a test scripts the turns the model takes, hands the fake to the agent
//! loop under test as an [`Llm`], then looks at the requests the loop made.
//!
//! ```
//! use agents::llm::fake::{FakeLlm, ScriptedTurn};
//! use agents::llm::{Conversation, LiveText, Step, TextKind, ToolDefinition};
//! use serde_json::json;
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let fake = FakeLlm::new("scripted-model");
//! fake.script([
//!     ScriptedTurn::tool_call("logs", json!({"service": "notifier"}))
//!         .reasoning("The notifier times out. Reading its logs."),
//!     ScriptedTurn::answer("The notifier drops packets."),
//! ]);
//!
//! // What a loop under test would do with the model it is given.
//! let logs = ToolDefinition::new("logs", "Last log lines of a service.", json!({"type": "object"}));
//! let mut conversation = Conversation::new("You are on call.", [logs], "The error rate is rising.");
//! let mut live: Vec<LiveText> = Vec::new();
//! let answer = loop {
//!     let turn = conversation.turn(&fake, &mut live).await?;
//!     match turn.step {
//!         Step::RunTools(calls) => {
//!             let results = calls.iter().map(|call| call.result("WARN packet loss 30%"));
//!             conversation.answer_tools(results)?;
//!         }
//!         Step::Finished { text } => break text,
//!         other => panic!("unexpected {other:?}"),
//!     }
//! };
//!
//! assert_eq!(answer, "The notifier drops packets.");
//! assert_eq!(live[0].kind, TextKind::Reasoning);
//! assert_eq!(fake.requests().len(), 2);
//! fake.assert_no_violations();
//! fake.assert_script_finished();
//! # Ok(())
//! # }
//! ```
//!
//! # What it enforces
//!
//! The fake checks every request against the one before it, as a provider
//! that remembers the conversation would. A request the real APIs reject, or
//! silently mishandle, is refused with [`LlmErrorKind::Rejected`] without
//! taking a turn of the script, and kept as a [`Violation`]:
//!
//! - the history was edited, reordered or shortened: it must be the history
//!   of the previous request, then the assistant turn the fake answered, as
//!   it was returned, then what the caller adds
//!   ([`Rule::HistoryRewritten`]);
//! - the system prompt or the tools changed in the middle of a conversation
//!   ([`Rule::SystemChanged`], [`Rule::ToolsChanged`]);
//! - tool calls were not answered: the turn after them must hold exactly one
//!   result per call and nothing else ([`Rule::ToolResultMissing`],
//!   [`Rule::ToolResultUnexpected`]);
//! - the results are not in the order of the calls
//!   ([`Rule::ToolResultOutOfOrder`]): the Claude API takes them in any
//!   order, but a provider that matches results to calls by position does
//!   not;
//! - the request does not end with a user turn ([`Rule::NoUserTurn`]);
//! - the model was asked more turns than the script holds
//!   ([`Rule::ScriptExhausted`]).
//!
//! A test of a loop ends with [`FakeLlm::assert_no_violations`], or asserts
//! on [`FakeLlm::violations`] when the misbehaviour is the point. A loop that
//! goes through a [`Conversation`](super::Conversation) cannot produce any of
//! them but the last.
//!
//! A request with no assistant turn starts a new conversation, with its own
//! system prompt and tools: that is always allowed. So is sending the last
//! request again after a truncated or refused turn or an error.
//!
//! # What it does not do
//!
//! It has no opinion on what the model is asked: prompts and tool
//! definitions are recorded, not judged. It streams each scripted text in
//! one piece. Durations are scripted, not measured.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ::claude::{ContentBlock, Message, Role, ToolDefinition, ToolUseBlock, Truncation};
use async_trait::async_trait;
use serde_json::{json, Value};

use super::error::{LlmError, LlmErrorKind};
use super::turn::{CallUsage, LiveSink, Refusal, Step, TextKind, TokenUsage, Turn, TurnRequest};
use super::Llm;

/// The token counts of a scripted turn that sets none.
pub const DEFAULT_TOKENS: TokenUsage = TokenUsage {
    input_tokens: 1000,
    output_tokens: 100,
    cache_creation_input_tokens: 0,
    cache_read_input_tokens: 0,
};

/// The duration of a scripted turn that sets none.
pub const DEFAULT_DURATION: Duration = Duration::from_millis(250);

/// What a scripted turn ends with.
#[derive(Debug, Clone, PartialEq)]
enum Outcome {
    /// Tool calls: name, input and an id when the test chose one.
    ToolCalls(Vec<(Option<String>, String, Value)>),
    Answer(String),
    Truncated {
        in_tool_call: bool,
    },
    Refused(Refusal),
    Error {
        kind: LlmErrorKind,
        message: String,
    },
}

/// One turn the fake model takes.
///
/// Built from what the turn ends with ([`ScriptedTurn::tool_call`],
/// [`ScriptedTurn::answer`], [`ScriptedTurn::truncated`],
/// [`ScriptedTurn::refused`], [`ScriptedTurn::error`]), then refined with
/// what comes before it and what it costs.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptedTurn {
    reasoning: Vec<String>,
    outcome: Outcome,
    tokens: Option<TokenUsage>,
    duration: Duration,
}

impl ScriptedTurn {
    fn ending_with(outcome: Outcome) -> Self {
        Self {
            reasoning: Vec::new(),
            outcome,
            tokens: Some(DEFAULT_TOKENS),
            duration: DEFAULT_DURATION,
        }
    }

    /// The model calls the tool `name` with `input`. Nothing checks that the
    /// tool exists or that the input fits it: a model gets both wrong.
    #[must_use]
    pub fn tool_call(name: impl Into<String>, input: Value) -> Self {
        Self::ending_with(Outcome::ToolCalls(vec![(None, name.into(), input)]))
    }

    /// The model calls one more tool in the same turn. No effect on a turn
    /// that does not end with tool calls.
    #[must_use]
    pub fn and_tool_call(mut self, name: impl Into<String>, input: Value) -> Self {
        if let Outcome::ToolCalls(calls) = &mut self.outcome {
            calls.push((None, name.into(), input));
        }
        self
    }

    /// Gives the last tool call of the turn this id, where the fake would
    /// have drawn `call_<n>`.
    #[must_use]
    pub fn with_call_id(mut self, id: impl Into<String>) -> Self {
        if let Outcome::ToolCalls(calls) = &mut self.outcome {
            if let Some(call) = calls.last_mut() {
                call.0 = Some(id.into());
            }
        }
        self
    }

    /// The model finishes its turn with this text. An empty text is a model
    /// that finishes with nothing.
    #[must_use]
    pub fn answer(text: impl Into<String>) -> Self {
        Self::ending_with(Outcome::Answer(text.into()))
    }

    /// The answer is cut by the output limit.
    #[must_use]
    pub fn truncated() -> Self {
        Self::ending_with(Outcome::Truncated {
            in_tool_call: false,
        })
    }

    /// The answer is cut by the output limit in the middle of a tool call.
    #[must_use]
    pub fn truncated_in_tool_call() -> Self {
        Self::ending_with(Outcome::Truncated { in_tool_call: true })
    }

    /// The provider declines to answer.
    #[must_use]
    pub fn refused() -> Self {
        Self::ending_with(Outcome::Refused(Refusal {
            category: Some("scripted".to_owned()),
            explanation: Some("The fake model was scripted to refuse.".to_owned()),
        }))
    }

    /// The call fails with an error of this kind, after the reasoning text
    /// of the turn, if any, was given live.
    #[must_use]
    pub fn error(kind: LlmErrorKind, message: impl Into<String>) -> Self {
        Self::ending_with(Outcome::Error {
            kind,
            message: message.into(),
        })
    }

    /// The model writes this reasoning before the rest of the turn. It is
    /// given live as [`TextKind::Reasoning`], one piece per call of this
    /// method, and kept in the assistant turn as a signed block that only
    /// the fake can rebuild: a loop that does not send it back as it was is
    /// caught.
    #[must_use]
    pub fn reasoning(mut self, text: impl Into<String>) -> Self {
        self.reasoning.push(text.into());
        self
    }

    /// Sets the token counts of the call.
    #[must_use]
    pub fn tokens(mut self, tokens: TokenUsage) -> Self {
        self.tokens = Some(tokens);
        self
    }

    /// The provider reports no token count, like a local model can.
    #[must_use]
    pub fn without_tokens(mut self) -> Self {
        self.tokens = None;
        self
    }

    /// Sets the duration the call reports.
    #[must_use]
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }
}

/// A request the fake received.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedRequest {
    /// The system prompt.
    pub system: String,
    /// The tools.
    pub tools: Vec<ToolDefinition>,
    /// The conversation.
    pub messages: Vec<Message>,
}

impl RecordedRequest {
    fn of(request: TurnRequest<'_>) -> Self {
        Self {
            system: request.system.to_owned(),
            tools: request.tools.to_vec(),
            messages: request.messages.to_vec(),
        }
    }
}

/// A rule of a conversation that a request can break.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rule {
    /// The history is not the previous one plus what was answered since.
    HistoryRewritten,
    /// The system prompt changed in the middle of a conversation.
    SystemChanged,
    /// The tools changed in the middle of a conversation.
    ToolsChanged,
    /// A tool call of the last turn has no result in the turn after it.
    ToolResultMissing,
    /// The turn after tool calls holds something else than their results,
    /// or a result appears where no call waits for one.
    ToolResultUnexpected,
    /// The results are not in the order of the calls.
    ToolResultOutOfOrder,
    /// The request is empty or does not end with a user turn.
    NoUserTurn,
    /// The model was asked more turns than the script holds.
    ScriptExhausted,
}

/// A request that broke a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The rule.
    pub rule: Rule,
    /// Position of the request among the requests the fake received, from 0.
    pub request: usize,
    /// What was wrong, for the person who reads the test failure.
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "request {}: {:?}: {}",
            self.request, self.rule, self.detail
        )
    }
}

/// What the fake remembers of the request it answered last.
#[derive(Debug, Clone)]
struct Previous {
    system: String,
    tools: Vec<ToolDefinition>,
    /// The messages of that request, then the assistant turn it was
    /// answered with, when there was one: what the next request starts with.
    history: Vec<Message>,
    /// The tool calls that turn made, which the next request answers.
    calls: Vec<ToolUseBlock>,
    /// The answer added an assistant turn to the history.
    answered: bool,
}

#[derive(Debug, Default)]
struct State {
    script: VecDeque<ScriptedTurn>,
    requests: Vec<RecordedRequest>,
    violations: Vec<Violation>,
    previous: Option<Previous>,
    /// Number of tool calls made so far, to draw their ids.
    calls_made: usize,
    /// Number of reasoning blocks made so far, to sign them.
    blocks_signed: usize,
}

/// A scripted model. See the [module documentation](self).
///
/// Cheap to clone: clones share the script and the records, so a test keeps
/// one while the loop under test owns another, boxed as an [`Llm`].
#[derive(Debug, Clone)]
pub struct FakeLlm {
    model: Arc<str>,
    state: Arc<Mutex<State>>,
}

impl FakeLlm {
    /// A fake that reports `model` as its identifier and has nothing to
    /// say yet.
    #[must_use]
    pub fn new(model: impl AsRef<str>) -> Self {
        Self {
            model: Arc::from(model.as_ref()),
            state: Arc::default(),
        }
    }

    /// Adds turns at the end of the script.
    pub fn script<I>(&self, turns: I)
    where
        I: IntoIterator<Item = ScriptedTurn>,
    {
        self.lock().script.extend(turns);
    }

    /// The requests received so far, in order, the refused ones included.
    #[must_use]
    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.lock().requests.clone()
    }

    /// The rules broken so far, in order.
    #[must_use]
    pub fn violations(&self) -> Vec<Violation> {
        self.lock().violations.clone()
    }

    /// Number of scripted turns the model has not taken yet.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.lock().script.len()
    }

    /// Panics when a request broke a rule, listing the violations.
    ///
    /// # Panics
    ///
    /// When [`violations`](Self::violations) is not empty.
    pub fn assert_no_violations(&self) {
        let violations = self.violations();
        assert!(
            violations.is_empty(),
            "the caller broke the rules of a model conversation: {violations:#?}"
        );
    }

    /// Panics when the model was not asked every turn of the script.
    ///
    /// # Panics
    ///
    /// When [`remaining`](Self::remaining) is not zero.
    pub fn assert_script_finished(&self) {
        let remaining = self.remaining();
        assert!(
            remaining == 0,
            "{remaining} scripted turn(s) were never asked for"
        );
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic while the lock is held does not make the records wrong.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn usage(&self, tokens: Option<TokenUsage>, duration: Duration) -> CallUsage {
        CallUsage {
            model: self.model.to_string(),
            tokens,
            duration,
        }
    }
}

#[async_trait]
impl Llm for FakeLlm {
    fn model(&self) -> &str {
        &self.model
    }

    async fn turn(
        &self,
        request: TurnRequest<'_>,
        live: &mut dyn LiveSink,
    ) -> Result<Turn, LlmError> {
        let mut state = self.lock();
        let position = state.requests.len();
        state.requests.push(RecordedRequest::of(request));

        let broken = check(request, state.previous.as_ref());
        let scripted = if broken.is_empty() {
            state.script.pop_front()
        } else {
            None
        };
        let Some(scripted) = scripted else {
            let broken = if broken.is_empty() {
                vec![(
                    Rule::ScriptExhausted,
                    "the script has no turn left for this request".to_owned(),
                )]
            } else {
                broken
            };
            let message = broken
                .iter()
                .map(|(_, detail)| detail.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            state
                .violations
                .extend(broken.into_iter().map(|(rule, detail)| Violation {
                    rule,
                    request: position,
                    detail,
                }));
            return Err(LlmError::new(
                LlmErrorKind::Rejected,
                format!("the fake model refuses the request: {message}"),
            )
            .with_status(400));
        };

        let mut content = Vec::new();
        if !scripted.reasoning.is_empty() {
            for piece in &scripted.reasoning {
                live.text(TextKind::Reasoning, piece);
            }
            state.blocks_signed += 1;
            content.push(ContentBlock::Other(json!({
                "type": "thinking",
                "thinking": scripted.reasoning.concat(),
                "signature": format!("fake-signature-{}", state.blocks_signed),
            })));
        }

        let usage = self.usage(scripted.tokens, scripted.duration);
        let step = match scripted.outcome {
            Outcome::Error { kind, message } => {
                return Err(LlmError::new(kind, message)
                    .with_usage(usage)
                    .with_live_text_emitted(!scripted.reasoning.is_empty()));
            }
            Outcome::ToolCalls(calls) => {
                let calls: Vec<ToolUseBlock> = calls
                    .into_iter()
                    .map(|(id, name, input)| {
                        state.calls_made += 1;
                        let id = id.unwrap_or_else(|| format!("call_{}", state.calls_made));
                        ToolUseBlock::new(id, name, input)
                    })
                    .collect();
                content.extend(calls.iter().cloned().map(ContentBlock::ToolUse));
                Step::RunTools(calls)
            }
            Outcome::Answer(text) => {
                if !text.is_empty() {
                    live.text(TextKind::Answer, &text);
                    content.push(ContentBlock::text(text.clone()));
                }
                Step::Finished { text }
            }
            Outcome::Truncated { in_tool_call } => Step::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call,
            },
            Outcome::Refused(refusal) => Step::Refused(refusal),
        };
        let turn = Turn::new(step, content, usage);

        let mut history = request.messages.to_vec();
        history.extend(turn.assistant.clone());
        state.previous = Some(Previous {
            system: request.system.to_owned(),
            tools: request.tools.to_vec(),
            history,
            calls: match &turn.step {
                Step::RunTools(calls) => calls.clone(),
                _ => Vec::new(),
            },
            answered: turn.assistant.is_some(),
        });
        Ok(turn)
    }
}

/// The rules `request` breaks, given the request answered before it.
fn check(request: TurnRequest<'_>, previous: Option<&Previous>) -> Vec<(Rule, String)> {
    let mut broken = Vec::new();
    let messages = request.messages;

    if messages.last().map(|message| message.role) != Some(Role::User) {
        broken.push((
            Rule::NoUserTurn,
            "the request must end with a user turn".to_owned(),
        ));
    }

    let continues = messages
        .iter()
        .any(|message| message.role == Role::Assistant);
    let Some(previous) = previous.filter(|_| continues) else {
        // A new conversation: nothing to compare it with, and no call that
        // a tool result could answer.
        if continues {
            broken.push((
                Rule::HistoryRewritten,
                "the first request holds an assistant turn the model never wrote".to_owned(),
            ));
        }
        if holds_tool_results(messages) {
            broken.push((
                Rule::ToolResultUnexpected,
                "a tool result answers no tool call".to_owned(),
            ));
        }
        return broken;
    };

    if request.system != previous.system {
        broken.push((
            Rule::SystemChanged,
            "the system prompt is not the one of the previous request".to_owned(),
        ));
    }
    if request.tools != previous.tools.as_slice() {
        broken.push((
            Rule::ToolsChanged,
            "the tools are not those of the previous request, in the same order".to_owned(),
        ));
    }

    let kept = previous.history.len();
    if let Some(index) = first_difference(messages, &previous.history) {
        let detail = if index >= messages.len() {
            format!(
                "the history lost its turns from position {index}: it had {kept} and has {}",
                messages.len()
            )
        } else if previous.answered && index == kept - 1 {
            format!("the assistant turn at position {index} is not the one the model returned")
        } else {
            format!("the turn at position {index} was changed since the previous request")
        };
        broken.push((Rule::HistoryRewritten, detail));
        return broken;
    }
    let added = &messages[kept..];

    if previous.calls.is_empty() {
        if holds_tool_results(added) {
            broken.push((
                Rule::ToolResultUnexpected,
                "a tool result answers no tool call of the last turn".to_owned(),
            ));
        }
        if added.iter().any(|message| message.role == Role::Assistant) {
            broken.push((
                Rule::HistoryRewritten,
                "an assistant turn was added that the model never wrote".to_owned(),
            ));
        }
    } else {
        check_tool_results(added, &previous.calls, &mut broken);
    }
    broken
}

/// Position of the first turn of `history` that `messages` does not repeat,
/// `None` when `messages` starts with the whole of `history`.
fn first_difference(messages: &[Message], history: &[Message]) -> Option<usize> {
    history
        .iter()
        .enumerate()
        .find(|(index, turn)| messages.get(*index) != Some(turn))
        .map(|(index, _)| index)
}

fn holds_tool_results(messages: &[Message]) -> bool {
    messages
        .iter()
        .flat_map(|message| &message.content)
        .any(|block| matches!(block, ContentBlock::ToolResult(_)))
}

/// Checks that `added` is one user turn holding the results of `calls`, one
/// each, in call order, and nothing else.
fn check_tool_results(added: &[Message], calls: &[ToolUseBlock], broken: &mut Vec<(Rule, String)>) {
    let expected: Vec<&str> = calls.iter().map(|call| call.id.as_str()).collect();
    let answer = match added {
        [answer] if answer.role == Role::User => answer,
        [] => {
            broken.push((
                Rule::ToolResultMissing,
                format!("no result for the tool call(s) {}", expected.join(", ")),
            ));
            return;
        }
        _ => {
            broken.push((
                Rule::ToolResultUnexpected,
                "tool calls are answered by exactly one user turn".to_owned(),
            ));
            return;
        }
    };

    let mut given: Vec<&str> = Vec::new();
    for block in &answer.content {
        match block {
            ContentBlock::ToolResult(result) => given.push(&result.tool_use_id),
            _ => broken.push((
                Rule::ToolResultUnexpected,
                "the turn that answers tool calls holds something else than tool results"
                    .to_owned(),
            )),
        }
    }

    let mut unanswered = expected.clone();
    for id in &given {
        match unanswered.iter().position(|expected| expected == id) {
            Some(index) => {
                unanswered.remove(index);
            }
            None => broken.push((
                Rule::ToolResultUnexpected,
                format!("the result for `{id}` answers no tool call of the last turn"),
            )),
        }
    }
    if !unanswered.is_empty() {
        broken.push((
            Rule::ToolResultMissing,
            format!("no result for the tool call(s) {}", unanswered.join(", ")),
        ));
    } else if given.len() == expected.len() && given != expected {
        broken.push((
            Rule::ToolResultOutOfOrder,
            format!(
                "the results are for {} but the calls were {}",
                given.join(", "),
                expected.join(", ")
            ),
        ));
    }
}

#[cfg(test)]
mod tests {
    use ::claude::ToolResultBlock;

    use super::*;
    use crate::llm::{LiveText, NoLiveText};

    fn tools() -> Vec<ToolDefinition> {
        vec![ToolDefinition::new(
            "logs",
            "Returns the last log lines of a service.",
            json!({"type": "object"}),
        )]
    }

    /// A caller that keeps its own history, as a loop written without
    /// `Conversation` would.
    struct ByHand {
        fake: FakeLlm,
        system: String,
        tools: Vec<ToolDefinition>,
        messages: Vec<Message>,
    }

    impl ByHand {
        fn new(fake: &FakeLlm) -> Self {
            Self {
                fake: fake.clone(),
                system: "You are on call.".to_owned(),
                tools: tools(),
                messages: vec![Message::user("The error rate is rising.")],
            }
        }

        async fn ask(&mut self) -> Result<Turn, LlmError> {
            let request = TurnRequest {
                system: &self.system,
                tools: &self.tools,
                messages: &self.messages,
            };
            let turn = self.fake.turn(request, &mut NoLiveText).await?;
            self.messages.extend(turn.assistant.clone());
            Ok(turn)
        }

        /// Asks for a turn that must be the tool calls of the script.
        async fn calls(&mut self) -> Vec<ToolUseBlock> {
            match self.ask().await.unwrap().step {
                Step::RunTools(calls) => calls,
                other => panic!("expected tool calls, got {other:?}"),
            }
        }

        fn answer(&mut self, results: impl IntoIterator<Item = ToolResultBlock>) {
            let content = results.into_iter().map(ContentBlock::ToolResult).collect();
            self.messages.push(Message::new(Role::User, content));
        }
    }

    fn rules(fake: &FakeLlm) -> Vec<Rule> {
        fake.violations().iter().map(|broken| broken.rule).collect()
    }

    /// The request is refused like a provider would, and the script is left
    /// as it was.
    async fn assert_refused(caller: &mut ByHand, rule: Rule) {
        let remaining = caller.fake.remaining();
        let error = caller.ask().await.unwrap_err();

        assert_eq!(error.kind(), LlmErrorKind::Rejected, "{error}");
        assert_eq!(error.status(), Some(400));
        assert_eq!(error.usage(), None);
        assert_eq!(
            rules(&caller.fake),
            [rule],
            "{:#?}",
            caller.fake.violations()
        );
        assert_eq!(caller.fake.remaining(), remaining);
    }

    fn two_step_script() -> [ScriptedTurn; 2] {
        [
            ScriptedTurn::tool_call("logs", json!({"service": "tasks"}))
                .and_tool_call("logs", json!({"service": "notifier"}))
                .reasoning("Two services look suspect."),
            ScriptedTurn::answer("The notifier drops packets."),
        ]
    }

    #[tokio::test]
    async fn a_script_is_replayed_turn_by_turn_and_the_requests_are_recorded() {
        let fake = FakeLlm::new("scripted-model");
        fake.script(two_step_script());
        assert_eq!(fake.model(), "scripted-model");
        assert_eq!(fake.remaining(), 2);
        let mut caller = ByHand::new(&fake);

        let calls = caller.calls().await;
        let seen: Vec<_> = calls
            .iter()
            .map(|call| (call.id.as_str(), call.name.as_str(), &call.input))
            .collect();
        assert_eq!(
            seen,
            [
                ("call_1", "logs", &json!({"service": "tasks"})),
                ("call_2", "logs", &json!({"service": "notifier"})),
            ]
        );
        caller.answer([calls[0].result("ok"), calls[1].error("packet loss")]);
        let done = caller.ask().await.unwrap();

        assert_eq!(
            done.step,
            Step::Finished {
                text: "The notifier drops packets.".to_owned()
            }
        );
        let requests = fake.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].system, "You are on call.");
        assert_eq!(requests[0].tools, tools());
        assert_eq!(
            requests[0].messages,
            [Message::user("The error rate is rising.")]
        );
        assert_eq!(requests[1].messages, caller.messages[..3]);
        fake.assert_no_violations();
        fake.assert_script_finished();
    }

    #[tokio::test]
    async fn a_turn_gives_its_text_live_and_reports_what_it_was_scripted_to_cost() {
        let fake = FakeLlm::new("scripted-model");
        let tokens = TokenUsage {
            input_tokens: 3120,
            output_tokens: 240,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 1800,
        };
        fake.script([
            ScriptedTurn::answer("Done.")
                .reasoning("First this.")
                .reasoning(" Then that.")
                .tokens(tokens)
                .duration(Duration::from_millis(2150)),
            ScriptedTurn::answer("Local.").without_tokens(),
        ]);
        let messages = [Message::user("Go.")];
        let request = TurnRequest {
            system: "",
            tools: &[],
            messages: &messages,
        };

        let mut live: Vec<LiveText> = Vec::new();
        let turn = fake.turn(request, &mut live).await.unwrap();

        let seen: Vec<_> = live
            .iter()
            .map(|piece| (piece.kind, piece.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (TextKind::Reasoning, "First this."),
                (TextKind::Reasoning, " Then that."),
                (TextKind::Answer, "Done."),
            ]
        );
        assert_eq!(
            turn.usage,
            CallUsage {
                model: "scripted-model".to_owned(),
                tokens: Some(tokens),
                duration: Duration::from_millis(2150),
            }
        );
        // The reasoning is in the turn to replay, signed.
        let assistant = turn.assistant.unwrap();
        assert_eq!(
            serde_json::to_value(&assistant.content[0]).unwrap(),
            json!({
                "type": "thinking",
                "thinking": "First this. Then that.",
                "signature": "fake-signature-1"
            })
        );

        let local = fake.turn(request, &mut NoLiveText).await.unwrap();
        assert_eq!(local.usage.tokens, None);
        assert_eq!(local.usage.duration, DEFAULT_DURATION);
    }

    #[tokio::test]
    async fn a_scripted_truncation_refusal_and_error_come_out_as_such() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([
            ScriptedTurn::truncated_in_tool_call(),
            ScriptedTurn::refused(),
            ScriptedTurn::error(LlmErrorKind::Unavailable, "Overloaded").reasoning("Hm."),
            ScriptedTurn::error(LlmErrorKind::QuotaExhausted, "No credits left"),
            ScriptedTurn::answer("Back."),
        ]);
        let mut caller = ByHand::new(&fake);

        let cut = caller.ask().await.unwrap();
        assert_eq!(
            cut.step,
            Step::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: true
            }
        );
        assert_eq!(cut.assistant, None);

        let refused = caller.ask().await.unwrap();
        let Step::Refused(refusal) = refused.step else {
            panic!("expected a refusal");
        };
        assert_eq!(refusal.category.as_deref(), Some("scripted"));

        let overloaded = caller.ask().await.unwrap_err();
        assert!(overloaded.is_transient());
        assert!(overloaded.live_text_emitted());
        assert_eq!(
            overloaded.usage().map(|usage| usage.tokens),
            Some(Some(DEFAULT_TOKENS))
        );

        let broke = caller.ask().await.unwrap_err();
        assert_eq!(broke.kind(), LlmErrorKind::QuotaExhausted);
        assert!(!broke.live_text_emitted());

        // The same request was sent five times: asking again is allowed.
        caller.ask().await.unwrap();
        assert_eq!(fake.requests().len(), 5);
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn asking_past_the_end_of_the_script_is_a_violation() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([ScriptedTurn::truncated()]);
        let mut caller = ByHand::new(&fake);
        caller.ask().await.unwrap();

        assert_refused(&mut caller, Rule::ScriptExhausted).await;
        assert_eq!(fake.violations()[0].request, 1);
        assert_eq!(fake.requests().len(), 2);
    }

    #[tokio::test]
    async fn a_history_that_was_edited_is_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script(two_step_script());
        let mut caller = ByHand::new(&fake);
        let calls = caller.calls().await;
        caller.answer([calls[0].result("a"), calls[1].result("b")]);

        // The opening message is reworded.
        caller.messages[0] = Message::user("The error rate is rising fast.");

        assert_refused(&mut caller, Rule::HistoryRewritten).await;
        assert!(fake.violations()[0].detail.contains("position 0"));
    }

    #[tokio::test]
    async fn an_assistant_turn_that_lost_its_reasoning_block_is_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script(two_step_script());
        let mut caller = ByHand::new(&fake);
        let calls = caller.calls().await;
        caller.answer([calls[0].result("a"), calls[1].result("b")]);

        // The loop rebuilt the assistant turn from the calls it understood.
        caller.messages[1].content.remove(0);

        assert_refused(&mut caller, Rule::HistoryRewritten).await;
        assert!(
            fake.violations()[0]
                .detail
                .contains("not the one the model returned"),
            "{}",
            fake.violations()[0]
        );
    }

    #[tokio::test]
    async fn a_history_that_was_reordered_or_shortened_is_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([
            ScriptedTurn::answer("First."),
            ScriptedTurn::answer("Second."),
            ScriptedTurn::answer("Third."),
        ]);
        let mut caller = ByHand::new(&fake);
        caller.ask().await.unwrap();
        caller.messages.push(Message::user("Go on."));
        caller.ask().await.unwrap();
        caller.messages.push(Message::user("And then?"));

        let whole = caller.messages.clone();
        caller.messages.swap(1, 3);
        assert_refused(&mut caller, Rule::HistoryRewritten).await;

        // Dropping the oldest exchange to save tokens is an edit too.
        caller.messages = whole[2..].to_vec();
        let error = caller.ask().await.unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::Rejected);
        assert_eq!(
            rules(&fake),
            [Rule::HistoryRewritten, Rule::HistoryRewritten]
        );
        assert_eq!(fake.remaining(), 1);
    }

    #[tokio::test]
    async fn a_truncated_turn_must_not_be_sent_back() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([ScriptedTurn::truncated(), ScriptedTurn::answer("Whole.")]);
        let mut caller = ByHand::new(&fake);
        caller.ask().await.unwrap();

        // The loop kept what it saw of the cut answer and went on.
        caller.messages.push(Message::assistant("The po"));
        caller.messages.push(Message::user("Go on."));

        assert_refused(&mut caller, Rule::HistoryRewritten).await;
    }

    #[tokio::test]
    async fn changing_the_system_prompt_or_the_tools_midway_is_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script(two_step_script());
        let mut caller = ByHand::new(&fake);
        let calls = caller.calls().await;
        caller.answer([calls[0].result("a"), calls[1].result("b")]);

        caller.system.push_str(" 3 calls left.");
        assert_refused(&mut caller, Rule::SystemChanged).await;

        caller.system = "You are on call.".to_owned();
        caller.tools.clear();
        let error = caller.ask().await.unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::Rejected);
        assert_eq!(rules(&fake), [Rule::SystemChanged, Rule::ToolsChanged]);

        // With both restored, the conversation goes on.
        caller.tools = tools();
        caller.ask().await.unwrap();
        fake.assert_script_finished();
    }

    #[tokio::test]
    async fn a_missing_tool_result_is_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script(two_step_script());
        let mut caller = ByHand::new(&fake);
        let calls = caller.calls().await;

        caller.answer([calls[0].result("a")]);

        assert_refused(&mut caller, Rule::ToolResultMissing).await;
        assert!(fake.violations()[0].detail.contains("call_2"));
    }

    #[tokio::test]
    async fn asking_again_without_answering_the_calls_is_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script(two_step_script());
        let mut caller = ByHand::new(&fake);
        caller.calls().await;

        // The request now ends with the assistant turn.
        let error = caller.ask().await.unwrap_err();

        assert_eq!(error.kind(), LlmErrorKind::Rejected);
        assert_eq!(rules(&fake), [Rule::NoUserTurn, Rule::ToolResultMissing]);
    }

    #[tokio::test]
    async fn tool_results_out_of_order_are_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script(two_step_script());
        let mut caller = ByHand::new(&fake);
        let calls = caller.calls().await;

        caller.answer([calls[1].result("b"), calls[0].result("a")]);

        assert_refused(&mut caller, Rule::ToolResultOutOfOrder).await;
    }

    #[tokio::test]
    async fn text_before_or_instead_of_the_tool_results_is_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script(two_step_script());
        let mut caller = ByHand::new(&fake);
        let calls = caller.calls().await;

        // A reminder slipped between the calls and their results.
        caller.messages.push(Message::user("3 calls left."));
        caller.answer([calls[0].result("a"), calls[1].result("b")]);
        assert_refused(&mut caller, Rule::ToolResultUnexpected).await;

        // A reminder inside the turn of the results.
        caller.messages.truncate(2);
        caller.messages.push(Message::new(
            Role::User,
            vec![
                calls[0].result("a").into(),
                calls[1].result("b").into(),
                ContentBlock::text("3 calls left."),
            ],
        ));
        let error = caller.ask().await.unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::Rejected);
        assert_eq!(
            rules(&fake),
            [Rule::ToolResultUnexpected, Rule::ToolResultUnexpected]
        );
    }

    #[tokio::test]
    async fn a_result_for_a_call_that_was_never_made_is_refused() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([
            ScriptedTurn::tool_call("logs", json!({})).with_call_id("toolu_custom"),
            ScriptedTurn::answer("Done."),
            ScriptedTurn::answer("Again."),
        ]);
        let mut caller = ByHand::new(&fake);
        let calls = caller.calls().await;
        assert_eq!(calls[0].id, "toolu_custom");

        caller.answer([
            calls[0].result("a"),
            ToolResultBlock::success("toolu_other", "b"),
        ]);
        assert_refused(&mut caller, Rule::ToolResultUnexpected).await;

        // Answered properly, the conversation goes on; a result where no
        // call waits is then refused too.
        caller.messages.pop();
        caller.answer([calls[0].result("a")]);
        caller.ask().await.unwrap();
        caller.answer([calls[0].result("a")]);
        let error = caller.ask().await.unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::Rejected);
        assert_eq!(
            rules(&fake),
            [Rule::ToolResultUnexpected, Rule::ToolResultUnexpected]
        );
    }

    #[tokio::test]
    async fn a_first_request_cannot_hold_turns_the_model_never_wrote() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([ScriptedTurn::answer("Hi.")]);
        let mut caller = ByHand::new(&fake);
        caller.messages.push(Message::assistant("I think"));

        let error = caller.ask().await.unwrap_err();

        assert_eq!(error.kind(), LlmErrorKind::Rejected);
        assert_eq!(rules(&fake), [Rule::NoUserTurn, Rule::HistoryRewritten]);

        let empty = FakeLlm::new("scripted-model");
        let request = TurnRequest {
            system: "",
            tools: &[],
            messages: &[],
        };
        empty.turn(request, &mut NoLiveText).await.unwrap_err();
        assert_eq!(rules(&empty), [Rule::NoUserTurn]);
    }

    #[tokio::test]
    async fn a_new_conversation_may_start_at_any_time_with_its_own_prompt_and_tools() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([
            ScriptedTurn::tool_call("logs", json!({})),
            ScriptedTurn::answer("Round two."),
        ]);
        let mut first = ByHand::new(&fake);
        first.calls().await;

        // The round ended while the call was running: the next round starts
        // over, with another prompt and no tool.
        let mut second = ByHand::new(&fake);
        second.system = "You are Red.".to_owned();
        second.tools.clear();
        second.ask().await.unwrap();

        fake.assert_no_violations();
        fake.assert_script_finished();
    }

    #[test]
    #[should_panic(expected = "broke the rules of a model conversation")]
    fn assert_no_violations_panics_when_a_rule_was_broken() {
        let fake = FakeLlm::new("scripted-model");
        fake.lock().violations.push(Violation {
            rule: Rule::ToolsChanged,
            request: 3,
            detail: "the tools changed".to_owned(),
        });
        fake.assert_no_violations();
    }

    #[test]
    #[should_panic(expected = "1 scripted turn(s) were never asked for")]
    fn assert_script_finished_panics_when_turns_are_left() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([ScriptedTurn::answer("Unused.")]);
        fake.assert_script_finished();
    }

    #[test]
    fn a_violation_reads_as_one_line() {
        let violation = Violation {
            rule: Rule::ToolResultMissing,
            request: 2,
            detail: "no result for the tool call(s) call_2".to_owned(),
        };
        assert_eq!(
            violation.to_string(),
            "request 2: ToolResultMissing: no result for the tool call(s) call_2"
        );
    }

    #[test]
    fn builders_that_do_not_apply_leave_the_turn_as_it_was() {
        let answer = ScriptedTurn::answer("Done.");
        assert_eq!(
            answer
                .clone()
                .and_tool_call("logs", json!({}))
                .with_call_id("x"),
            answer
        );
    }
}
