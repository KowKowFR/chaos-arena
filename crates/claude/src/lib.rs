//! Client for the Claude Messages API.
//!
//! [`Client::create_message`] sends a typed [`MessagesRequest`] to
//! `POST /v1/messages` with the `x-api-key` and `anthropic-version` headers,
//! retries 429, 5xx and transient transport errors as its [`RetryPolicy`]
//! says, and returns a typed [`MessagesResponse`] or an [`Error`].
//! [`Client::stream_message`] does the same with a streamed response.
//! [`Client::list_models`] reads every page of `GET /v1/models`: the models
//! the key can use, as [`ModelEntry`] values.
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
//!
//! # Streaming
//!
//! [`Client::stream_message`] sends the same request with `"stream": true`
//! and returns a [`MessageStream`]: the text as the model writes it, then the
//! same [`MessagesResponse`] that [`Client::create_message`] would have
//! returned, so the conversation continues exactly as above.
//!
//! ```no_run
//! use claude::{Client, MessagesRequest, NextStep, StreamUpdate, ThinkingConfig, ThinkingDisplay};
//!
//! # fn show(text: &str) {}
//! # fn run(name: &str, input: &serde_json::Value) -> String { todo!() }
//! # async fn example(client: Client, request: MessagesRequest) -> Result<(), Box<dyn std::error::Error>> {
//! // Ask for the progress notes the model writes between two tool calls.
//! let mut request =
//!     request.thinking(ThinkingConfig::adaptive().display(ThinkingDisplay::Updates));
//!
//! let mut stream = client.stream_message(&request).await?;
//! while let Some(update) = stream.next().await? {
//!     match update {
//!         StreamUpdate::Text { text, .. } | StreamUpdate::Thinking { text, .. } => show(&text),
//!         _ => {}
//!     }
//! }
//! let response = stream.finish().await?;
//!
//! if let NextStep::RunTools(calls) = response.next_step() {
//!     let results = calls.iter().map(|call| call.result(run(&call.name, &call.input)));
//!     let results = response.tool_results_message(results)?;
//!     request.messages.push(response.assistant_message());
//!     request.messages.push(results);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! What a spectator can read while the model works:
//!
//! - the text of the answer, as [`StreamUpdate::Text`];
//! - readable thinking, as [`StreamUpdate::Thinking`], only when the request
//!   asks for it with [`ThinkingDisplay`]. This matters with tools: current
//!   models put what they write between two tool calls in `thinking` blocks,
//!   which stream empty by default.
//!
//! Tool input is never given in pieces. Its JSON arrives in fragments that
//! are accumulated per content block and parsed when the block stops: a tool
//! call comes whole in [`StreamUpdate::Block`] and in the final response.
//!
//! The request is retried, as the [`RetryPolicy`] says, until the message
//! starts; a stream that fails later is never retried by the client, since
//! its text may already be in front of spectators. The [`StreamError`] it
//! returns holds what was received and tells whether anything was yielded.
//! A stream has no limit on its total duration, only on its silences:
//! [`ClientBuilder::stream_idle_timeout`].
//!
//! The three layers are usable on their own: [`SseDecoder`] turns the bytes
//! of a body into server-sent events whatever the chunking, [`StreamEvent`]
//! types them, and [`MessageAccumulator`] folds them into the response.
//!
//! # Prompt caching
//!
//! A conversation sends the same tools, system prompt and earlier turns on
//! every request. With cache breakpoints ([`CacheControl`]) the API keeps
//! what it processed of that prefix for five minutes, and a request that
//! starts with the same bytes reads it at a fraction of the input price.
//! Two breakpoints cover a tool loop:
//!
//! - one on the last block of the system prompt, which caches the tools and
//!   the system prompt: what a new conversation with the same setup reuses;
//! - the automatic one of the request, which the API puts on its last block,
//!   so that it follows the conversation as it grows: each request reads
//!   what the previous one wrote, and writes what was added since.
//!
//! ```no_run
//! use claude::{CacheControl, Client, Message, MessagesRequest, TextBlock, ToolDefinition};
//!
//! # async fn example(client: Client, tools: Vec<ToolDefinition>) -> Result<(), claude::Error> {
//! let system = TextBlock::new("You are the on-call engineer.").cache_control(CacheControl::ephemeral());
//! let request = MessagesRequest::new(
//!     "claude-opus-5-5",
//!     1024,
//!     vec![Message::user("Is the checkout service healthy?")],
//! )
//! .system(vec![system])
//! .tools(tools)
//! .cache_control(CacheControl::ephemeral());
//!
//! let usage = client.create_message(&request).await?.usage;
//! println!(
//!     "{} tokens written to the cache, {} read from it, {} neither",
//!     usage.cache_creation_input_tokens, usage.cache_read_input_tokens, usage.input_tokens
//! );
//! # Ok(())
//! # }
//! ```

mod accumulator;
mod client;
mod conversation;
mod error;
mod events;
mod models;
mod retry;
mod sse;
mod stream;
mod tools;
mod types;

pub use accumulator::{MessageAccumulator, PartialMessage, StreamUpdate};
pub use client::{Client, ClientBuilder, API_VERSION, DEFAULT_BASE_URL, DEFAULT_TIMEOUT};
pub use conversation::{NextStep, ToolResultsError, Truncation};
pub use error::{Error, StreamError, StreamErrorKind};
pub use events::{ContentDelta, StreamEvent};
pub use models::{ModelEntry, MODELS_PAGE_LIMIT};
pub use retry::{RetryPolicy, Sleeper, TokioSleeper};
pub use sse::{SseDecoder, SseEvent};
pub use stream::MessageStream;
pub use tools::{ToolChoice, ToolDefinition, ToolResultBlock, ToolResultContent, ToolUseBlock};
pub use types::{
    CacheControl, ContentBlock, Effort, Message, MessagesRequest, MessagesResponse, OutputConfig,
    Role, StopDetails, StopReason, SystemPrompt, TextBlock, ThinkingConfig, ThinkingDisplay, Usage,
    THINKING_DISPLAY_UPDATES_BETA,
};
