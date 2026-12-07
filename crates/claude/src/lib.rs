//! Client for the Claude Messages API.
//!
//! [`Client::create_message`] sends a typed [`MessagesRequest`] to
//! `POST /v1/messages` with the `x-api-key` and `anthropic-version` headers,
//! retries 429, 5xx and transient transport errors as its [`RetryPolicy`]
//! says, and returns a typed [`MessagesResponse`] or an [`Error`].
//!
//! The base URL and the API key are constructor inputs: the binary reads the
//! key from its environment and passes it in, tests point the client at a
//! local fake server.
//!
//! ```no_run
//! use claude::{Client, Message, MessagesRequest, StopReason, DEFAULT_BASE_URL};
//!
//! # async fn example(api_key: String) -> Result<(), claude::Error> {
//! let client = Client::new(DEFAULT_BASE_URL, api_key)?;
//! let request = MessagesRequest::new(
//!     "claude-opus-5-5",
//!     1024,
//!     vec![Message::user("Which pod is crash-looping?")],
//! )
//! .system("You are the on-call engineer.");
//!
//! let response = client.create_message(&request).await?;
//! if response.stop_reason == Some(StopReason::EndTurn) {
//!     println!("{}", response.text());
//! }
//! println!("{} output tokens", response.usage.output_tokens);
//! # Ok(())
//! # }
//! ```
//!
//! # Tool use
//!
//! A request can carry [`ToolDefinition`]s. The model then answers with
//! [`ToolUseBlock`]s, which the caller runs and answers with
//! [`ToolResultBlock`]s in the next request.
//! [`MessagesResponse::next_step`] tells what a response asks for, and
//! [`MessagesResponse::assistant_message`] and
//! [`MessagesResponse::tool_results_message`] build the two turns to append.
//! The loop around these calls is the caller's.
//!
//! ```no_run
//! use claude::{Client, Message, MessagesRequest, NextStep, ToolDefinition};
//! use serde_json::json;
//!
//! # fn run(name: &str, input: &serde_json::Value) -> Result<String, String> { todo!() }
//! # async fn example(client: Client) -> Result<(), Box<dyn std::error::Error>> {
//! let mut request = MessagesRequest::new(
//!     "claude-opus-5-5",
//!     1024,
//!     vec![Message::user("Is the checkout service healthy?")],
//! )
//! .tools([ToolDefinition::new(
//!     "pods",
//!     "Lists the pods of a service with their status. Call it to check whether a service runs.",
//!     json!({
//!         "type": "object",
//!         "properties": {"service": {"type": "string", "description": "Service name"}},
//!         "required": ["service"]
//!     }),
//! )]);
//!
//! let response = client.create_message(&request).await?;
//! if let NextStep::RunTools(calls) = response.next_step() {
//!     // The input is model output: validate it before running anything.
//!     let results = calls.iter().map(|call| match run(&call.name, &call.input) {
//!         Ok(output) => call.result(output),
//!         Err(message) => call.error(message),
//!     });
//!     let results = response.tool_results_message(results)?;
//!     request.messages.push(response.assistant_message());
//!     request.messages.push(results);
//!
//!     let answer = client.create_message(&request).await?;
//!     println!("{}", answer.text());
//! }
//! # Ok(())
//! # }
//! ```

mod accumulator;
mod client;
mod conversation;
mod error;
mod events;
mod retry;
mod sse;
mod tools;
mod types;

pub use accumulator::{MessageAccumulator, PartialMessage, StreamUpdate};
pub use client::{Client, ClientBuilder, API_VERSION, DEFAULT_BASE_URL, DEFAULT_TIMEOUT};
pub use conversation::{NextStep, ToolResultsError, Truncation};
pub use error::{Error, StreamErrorKind};
pub use events::{ContentDelta, StreamEvent};
pub use retry::{RetryPolicy, Sleeper, TokioSleeper};
pub use sse::{SseDecoder, SseEvent};
pub use tools::{ToolChoice, ToolDefinition, ToolResultBlock, ToolResultContent, ToolUseBlock};
pub use types::{
    ContentBlock, Message, MessagesRequest, MessagesResponse, Role, StopDetails, StopReason,
    SystemPrompt, TextBlock, ThinkingConfig, ThinkingDisplay, Usage, THINKING_DISPLAY_UPDATES_BETA,
};
