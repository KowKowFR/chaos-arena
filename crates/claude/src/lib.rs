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

mod client;
mod error;
mod retry;
mod tools;
mod types;

pub use client::{Client, ClientBuilder, API_VERSION, DEFAULT_BASE_URL, DEFAULT_TIMEOUT};
pub use error::Error;
pub use retry::{RetryPolicy, Sleeper, TokioSleeper};
pub use tools::{ToolChoice, ToolDefinition, ToolResultBlock, ToolResultContent, ToolUseBlock};
pub use types::{
    ContentBlock, Message, MessagesRequest, MessagesResponse, Role, StopDetails, StopReason,
    SystemPrompt, TextBlock, Usage,
};
