//! Streamed messages against a local fake of `POST /v1/messages`.
//!
//! Like the other fixtures, the streams in `tests/fixtures/*.sse` are not
//! recordings: the project has no API key yet. They are raw server-sent
//! event text transcribed from the event shapes and the example streams of
//! the API documentation (Streaming messages, Thinking, Fine-grained tool
//! streaming, Errors, and the stream events of the Messages reference), and
//! must be replaced by real recordings once the key is available.
//!
//! Each complete stream is the streamed form of a `message_*.json` fixture,
//! which the tests compare it with. What the documentation does not show was
//! chosen for that comparison: the `caller` of a `tool_use` block in
//! `content_block_start`, the `thinking` signatures, the token counts, and
//! where `max_tokens` cuts the input of the tool call in
//! `stream_max_tokens_tool_use.sse`. `stream_unknown.sse` is synthetic on
//! purpose, like `message_future_fields.json`.
//!
//! Two fake servers are used: `wiremock` when the whole body can be served at
//! once, and a few lines of TCP when the test is about how the body arrives
//! (in pieces, with pauses, or not to its end).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use claude::{
    Client, Error, Message, MessagesRequest, MessagesResponse, NextStep, RetryPolicy, Sleeper,
    StopReason, StreamErrorKind, StreamUpdate, ThinkingConfig, ThinkingDisplay, ToolChoice,
    ToolDefinition, Truncation, API_VERSION,
};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const API_KEY: &str = "sk-ant-test-0123456789";

const STREAM_TEXT: &str = include_str!("fixtures/stream_text.sse");
const STREAM_TOOL_USE: &str = include_str!("fixtures/stream_tool_use.sse");
const STREAM_TOOL_FINAL: &str = include_str!("fixtures/stream_tool_final.sse");
const STREAM_PARALLEL: &str = include_str!("fixtures/stream_tool_use_parallel.sse");
const STREAM_UPDATES: &str = include_str!("fixtures/stream_thinking_updates.sse");
const STREAM_UNKNOWN: &str = include_str!("fixtures/stream_unknown.sse");
const STREAM_ERROR_MIDWAY: &str = include_str!("fixtures/stream_error_midway.sse");
const STREAM_CUT: &str = include_str!("fixtures/stream_cut.sse");
const STREAM_MAX_TOKENS: &str = include_str!("fixtures/stream_max_tokens_tool_use.sse");

const MESSAGE_SUCCESS: &str = include_str!("fixtures/message_success.json");
const MESSAGE_TOOL_USE: &str = include_str!("fixtures/message_tool_use.json");
const MESSAGE_TOOL_FINAL: &str = include_str!("fixtures/message_tool_final.json");
const MESSAGE_PARALLEL: &str = include_str!("fixtures/message_tool_use_parallel.json");
const MESSAGE_UPDATES: &str = include_str!("fixtures/message_thinking_updates.json");
const MESSAGE_FUTURE_FIELDS: &str = include_str!("fixtures/message_future_fields.json");
const REQUEST_BASIC: &str = include_str!("fixtures/request_basic.json");
const REQUEST_TOOL_STEP1: &str = include_str!("fixtures/request_tool_step1.json");
const REQUEST_TOOL_STEP2: &str = include_str!("fixtures/request_tool_step2.json");
const ERROR_OVERLOADED: &str = include_str!("fixtures/error_overloaded.json");
const ERROR_INVALID_REQUEST: &str = include_str!("fixtures/error_invalid_request.json");

const OVERLOADED_EVENT: &str = concat!(
    "event: error\n",
    "data: {\"type\": \"error\", \"error\": {\"type\": \"overloaded_error\", \"message\": \"Overloaded\"}}\n\n",
);
const INVALID_REQUEST_EVENT: &str = concat!(
    "event: error\n",
    "data: {\"type\": \"error\", \"error\": {\"type\": \"invalid_request_error\", \"message\": \"Nope\"}}\n\n",
);

/// Records the waits the client asks for and returns at once.
#[derive(Debug, Default)]
struct RecordingSleeper {
    waits: Mutex<Vec<Duration>>,
}

impl RecordingSleeper {
    fn waits(&self) -> Vec<Duration> {
        self.waits.lock().unwrap().clone()
    }
}

impl Sleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        self.waits.lock().unwrap().push(duration);
        Box::pin(std::future::ready(()))
    }
}

/// Backoff of 100 ms, 200 ms, 400 ms... without jitter, so waits are exact.
fn exact_policy(max_attempts: u32) -> RetryPolicy {
    RetryPolicy {
        max_attempts,
        initial_backoff: Duration::from_millis(100),
        jitter: 0.0,
        ..RetryPolicy::default()
    }
}

fn client(base_url: &str, policy: RetryPolicy) -> (Client, Arc<RecordingSleeper>) {
    let sleeper = Arc::new(RecordingSleeper::default());
    let client = Client::builder(base_url, API_KEY)
        .retry_policy(policy)
        .sleeper(sleeper.clone())
        .build()
        .unwrap();
    (client, sleeper)
}

fn basic_request() -> MessagesRequest {
    MessagesRequest::new(
        "claude-opus-5-5",
        1024,
        vec![
            Message::user("The checkout service is down."),
            Message::assistant("Checking the pods."),
            Message::user("Go on."),
        ],
    )
    .system("You are the on-call engineer.")
    .stop_sequences(["DONE"])
}

fn weather_request() -> MessagesRequest {
    MessagesRequest::new(
        "claude-sonnet-5-5",
        1024,
        vec![Message::user("What is the weather in Paris?")],
    )
    .tools([ToolDefinition::new(
        "get_weather",
        "Get current weather for a location",
        json!({
            "type": "object",
            "properties": {
                "location": {"type": "string", "description": "City name"}
            },
            "required": ["location"]
        }),
    )])
    .tool_choice(ToolChoice::auto())
}

fn parse(json: &str) -> Value {
    serde_json::from_str(json).unwrap()
}

fn decode(fixture: &str) -> MessagesResponse {
    serde_json::from_str(fixture).unwrap()
}

/// `fixture` with `"stream": true`: what a streamed request must send.
fn streamed(fixture: &str) -> Value {
    let mut body = parse(fixture);
    body["stream"] = json!(true);
    body
}

fn sse(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
}

/// Serves `responses` in order, one request each.
async fn serve_in_order(server: &MockServer, responses: Vec<ResponseTemplate>) {
    for response in responses {
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(response)
            .up_to_n_times(1)
            .expect(1)
            .mount(server)
            .await;
    }
}

/// A server that answers every request with the stream `body`.
async fn serving(body: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(sse(body))
        .mount(&server)
        .await;
    server
}

/// The JSON bodies the server received, in order.
async fn sent_bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

/// Reads a stream to its end: the answer text given live, the completed
/// blocks and the final response.
async fn read_all(
    client: &Client,
    request: &MessagesRequest,
) -> (String, Vec<Value>, MessagesResponse) {
    let mut stream = client.stream_message(request).await.unwrap();
    let mut shown = String::new();
    let mut blocks = Vec::new();
    while let Some(update) = stream.next().await.unwrap() {
        match update {
            StreamUpdate::Text { text, .. } => shown.push_str(&text),
            StreamUpdate::Block { block, .. } => blocks.push(serde_json::to_value(block).unwrap()),
            _ => {}
        }
    }
    (shown, blocks, stream.finish().await.unwrap())
}

/// What the TCP fake does on a connection once it has read the request.
enum Action {
    /// Sends these bytes of the body, as one HTTP chunk.
    Send(Vec<u8>),
    /// Sends nothing for a while.
    Pause(Duration),
    /// Waits until the test calls `notify_one`.
    WaitFor(Arc<Notify>),
    /// Ends the body properly.
    End,
}

fn send(text: &str) -> Action {
    Action::Send(text.as_bytes().to_vec())
}

/// A fake server speaking just enough HTTP/1.1 to stream a chunked response.
/// The nth connection gets the nth script; `respond` tells whether the
/// response head is sent at all. A script that does not finish with
/// [`Action::End`] closes the connection in the middle of the body.
struct RawServer {
    base_url: String,
    connections: Arc<AtomicUsize>,
}

impl RawServer {
    async fn start(scripts: Vec<Vec<Action>>) -> Self {
        Self::start_with(scripts, true).await
    }

    /// A server that reads requests and never answers them.
    async fn silent(connections: usize) -> Self {
        let scripts = (0..connections)
            .map(|_| vec![Action::Pause(Duration::from_secs(30))])
            .collect();
        Self::start_with(scripts, false).await
    }

    async fn start_with(scripts: Vec<Vec<Action>>, respond: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let connections = Arc::new(AtomicUsize::new(0));
        let accepted = connections.clone();

        tokio::spawn(async move {
            for script in scripts {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                accepted.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(Self::serve(socket, script, respond));
            }
        });

        Self {
            base_url,
            connections,
        }
    }

    async fn serve(mut socket: TcpStream, script: Vec<Action>, respond: bool) {
        Self::read_request(&mut socket).await;
        if respond {
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
                        request-id: req_raw\r\nconnection: close\r\n\
                        transfer-encoding: chunked\r\n\r\n";
            if socket.write_all(head.as_bytes()).await.is_err() {
                return;
            }
        }
        for action in script {
            let written = match action {
                Action::Send(bytes) => {
                    let mut chunk = format!("{:x}\r\n", bytes.len()).into_bytes();
                    chunk.extend_from_slice(&bytes);
                    chunk.extend_from_slice(b"\r\n");
                    socket.write_all(&chunk).await
                }
                Action::Pause(duration) => {
                    tokio::time::sleep(duration).await;
                    Ok(())
                }
                Action::WaitFor(notify) => {
                    notify.notified().await;
                    Ok(())
                }
                Action::End => socket.write_all(b"0\r\n\r\n").await,
            };
            if written.is_err() || socket.flush().await.is_err() {
                return;
            }
        }
    }

    /// Reads the head of the request and the body its `content-length`
    /// announces.
    async fn read_request(socket: &mut TcpStream) {
        let mut received = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let head_end = received.windows(4).position(|window| window == b"\r\n\r\n");
            if let Some(head_end) = head_end {
                let head = String::from_utf8_lossy(&received[..head_end]).to_lowercase();
                let length: usize = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .map_or(0, |value| value.trim().parse().unwrap());
                if received.len() >= head_end + 4 + length {
                    return;
                }
            }
            match socket.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(read) => received.extend_from_slice(&buffer[..read]),
            }
        }
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

#[tokio::test]
async fn streamed_text_is_yielded_then_the_response_is_returned() {
    let server = serving(STREAM_TEXT).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let mut stream = client.stream_message(&basic_request()).await.unwrap();
    assert_eq!(stream.request_id(), None);
    let mut updates = Vec::new();
    while let Some(update) = stream.next().await.unwrap() {
        updates.push(update);
    }
    // `None` again, however often it is asked.
    assert_eq!(stream.next().await.unwrap(), None);
    let response = stream.finish().await.unwrap();

    let texts: Vec<_> = updates.iter().filter_map(StreamUpdate::live_text).collect();
    assert_eq!(texts, ["Hi", "! My name is", " Claude."]);
    assert!(
        matches!(updates.last(), Some(StreamUpdate::Block { index: 0, block }) if block.as_text() == Some("Hi! My name is Claude.")),
        "{updates:?}"
    );
    assert_eq!(response, decode(MESSAGE_SUCCESS));
    assert_eq!(response.usage.input_tokens, 2095);
    assert_eq!(response.usage.output_tokens, 503);
    assert_eq!(response.usage.cache_creation_input_tokens, 2051);
    assert_eq!(response.usage.cache_read_input_tokens, 1024);
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn streamed_request_is_the_request_with_stream_set_and_the_same_headers() {
    let server = serving(STREAM_TEXT).await;
    let (client, _) = client(&server.uri(), exact_policy(3));

    client
        .stream_message(&basic_request())
        .await
        .unwrap()
        .finish()
        .await
        .unwrap();

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let header = |name: &str| {
        requests[0]
            .headers
            .get(name)
            .map(|value| value.to_str().unwrap().to_owned())
    };
    assert_eq!(header("x-api-key").as_deref(), Some(API_KEY));
    assert_eq!(header("anthropic-version").as_deref(), Some(API_VERSION));
    assert_eq!(header("content-type").as_deref(), Some("application/json"));
    assert_eq!(header("anthropic-beta"), None);
    assert_eq!(
        serde_json::from_slice::<Value>(&requests[0].body).unwrap(),
        streamed(REQUEST_BASIC)
    );
}

#[tokio::test]
async fn every_complete_stream_ends_with_the_response_of_the_non_streaming_call() {
    for (stream, message) in [
        (STREAM_TEXT, MESSAGE_SUCCESS),
        (STREAM_TOOL_USE, MESSAGE_TOOL_USE),
        (STREAM_TOOL_FINAL, MESSAGE_TOOL_FINAL),
        (STREAM_PARALLEL, MESSAGE_PARALLEL),
        (STREAM_UPDATES, MESSAGE_UPDATES),
        (STREAM_UNKNOWN, MESSAGE_FUTURE_FIELDS),
    ] {
        let streaming = serving(stream).await;
        let plain = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(message, "application/json"))
            .mount(&plain)
            .await;

        let (shown, blocks, streamed) = read_all(
            &client(&streaming.uri(), exact_policy(1)).0,
            &basic_request(),
        )
        .await;
        let created = client(&plain.uri(), exact_policy(1))
            .0
            .create_message(&basic_request())
            .await
            .unwrap();

        assert_eq!(streamed, created);
        assert_eq!(streamed.next_step(), created.next_step());
        assert_eq!(
            serde_json::to_value(streamed.assistant_message()).unwrap(),
            serde_json::to_value(created.assistant_message()).unwrap()
        );
        // What was given along the way is what the response holds.
        assert_eq!(
            json!(blocks),
            serde_json::to_value(&created.content).unwrap()
        );
        assert_eq!(shown, created.text());
    }
}

#[tokio::test]
async fn two_step_tool_conversation_works_on_streamed_responses() {
    let server = MockServer::start().await;
    serve_in_order(&server, vec![sse(STREAM_TOOL_USE), sse(STREAM_TOOL_FINAL)]).await;
    let (client, _) = client(&server.uri(), RetryPolicy::none());
    let mut request = weather_request();

    // Step 1: the text is forwarded as it comes, then the model asks for
    // the tool.
    let (shown, _, first) = read_all(&client, &request).await;
    assert_eq!(shown, "Let me check the weather.");
    let NextStep::RunTools(calls) = first.next_step() else {
        panic!("expected RunTools, got {:?}", first.next_step());
    };
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "get_weather");
    assert_eq!(calls[0].input, json!({"location": "Paris"}));

    // Step 2: the assistant turn and the tool result go back, exactly as
    // after a non-streamed response.
    let results = first
        .tool_results_message([calls[0].result("72°F and sunny")])
        .unwrap();
    request.messages.push(first.assistant_message());
    request.messages.push(results);
    let (shown, _, second) = read_all(&client, &request).await;

    assert_eq!(shown, "It is 72°F and sunny in Paris right now.");
    assert_eq!(
        second.next_step(),
        NextStep::Finished {
            stop_sequence: None
        }
    );
    assert_eq!(second.usage.input_tokens, 521);
    assert_eq!(second.usage.output_tokens, 39);

    let sent = sent_bodies(&server).await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], streamed(REQUEST_TOOL_STEP1));
    // The thinking block and its signature, rebuilt from deltas, are sent
    // back as the non-streaming conversation sends them.
    assert_eq!(sent[1], streamed(REQUEST_TOOL_STEP2));
}

#[tokio::test]
async fn parallel_tool_calls_come_whole_and_in_order() {
    let server = serving(STREAM_PARALLEL).await;
    let (client, _) = client(&server.uri(), RetryPolicy::none());

    let mut stream = client.stream_message(&weather_request()).await.unwrap();
    let mut calls = Vec::new();
    while let Some(update) = stream.next().await.unwrap() {
        if let StreamUpdate::Block { index, block } = update {
            if let Some(call) = block.as_tool_use() {
                calls.push((index, call.name.clone(), call.input.clone()));
            }
        }
    }
    let response = stream.finish().await.unwrap();

    assert_eq!(
        calls,
        [
            (
                2,
                "get_weather".to_owned(),
                json!({"location": "San Francisco, CA", "unit": "celsius"})
            ),
            (
                3,
                "get_time".to_owned(),
                json!({"timezone": "Europe/Paris"})
            ),
            (
                4,
                "get_weather".to_owned(),
                json!({"location": "Paris", "unit": "celsius"})
            ),
        ]
    );
    let NextStep::RunTools(to_run) = response.next_step() else {
        panic!("expected RunTools, got {:?}", response.next_step());
    };
    assert_eq!(to_run.len(), 3);
    assert_eq!(response.usage.output_tokens, 164);
}

#[tokio::test]
async fn updates_display_sends_its_beta_and_progress_text_is_yielded_live() {
    let server = serving(STREAM_UPDATES).await;
    let (client, _) = client(&server.uri(), RetryPolicy::none());
    let request =
        weather_request().thinking(ThinkingConfig::adaptive().display(ThinkingDisplay::Updates));

    let mut stream = client.stream_message(&request).await.unwrap();
    let mut progress = Vec::new();
    while let Some(update) = stream.next().await.unwrap() {
        if let StreamUpdate::Thinking { index, text } = update {
            progress.push((index, text));
        }
    }
    let response = stream.finish().await.unwrap();

    assert_eq!(
        progress,
        [
            (
                1,
                "Confirmed the retry path never refreshes the expired token.".to_owned()
            ),
            (1, " Editing auth.py to add the refresh call.".to_owned()),
        ]
    );
    assert_eq!(response, decode(MESSAGE_UPDATES));

    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests[0].headers.get("anthropic-beta").unwrap(),
        "thinking-display-updates-2026-08-18"
    );
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(
        body["thinking"],
        json!({"type": "adaptive", "display": "updates"})
    );
    assert_eq!(body["stream"], json!(true));
}

#[tokio::test]
async fn finish_reads_the_rest_of_the_stream() {
    let server = serving(STREAM_TOOL_USE).await;
    let (client, _) = client(&server.uri(), RetryPolicy::none());

    // Without reading any update.
    let stream = client.stream_message(&weather_request()).await.unwrap();
    assert_eq!(stream.finish().await.unwrap(), decode(MESSAGE_TOOL_USE));

    // After reading some.
    let mut stream = client.stream_message(&weather_request()).await.unwrap();
    stream.next().await.unwrap();
    stream.next().await.unwrap();
    let partial = stream.partial();
    assert_eq!(partial.id.as_deref(), Some("msg_01Aq9w938a90dw8q"));
    assert_eq!(partial.model.as_deref(), Some("claude-sonnet-5-5"));
    assert_eq!(stream.finish().await.unwrap(), decode(MESSAGE_TOOL_USE));
}

#[tokio::test]
async fn max_tokens_inside_a_tool_call_is_a_truncated_response_not_an_error() {
    let server = serving(STREAM_MAX_TOKENS).await;
    let (client, _) = client(&server.uri(), RetryPolicy::none());

    let (shown, _, response) = read_all(&client, &weather_request()).await;

    assert_eq!(shown, "Let me check the weather.");
    assert_eq!(response.stop_reason, Some(StopReason::MaxTokens));
    assert_eq!(
        response.next_step(),
        NextStep::Truncated {
            limit: Truncation::MaxTokens,
            in_tool_call: true
        }
    );
    // The cut input is kept as the text received, never as an empty input.
    assert_eq!(
        response.tool_calls().next().unwrap().input,
        json!("{\"location\": \"San Fra")
    );
}

#[tokio::test]
async fn invalid_tool_input_in_a_usable_response_fails_finish_with_what_was_received() {
    let broken = STREAM_TOOL_USE.replace(r#""partial_json":"is\"}""#, r#""partial_json":"is\"""#);
    let server = serving(&broken).await;
    let (client, _) = client(&server.uri(), exact_policy(3));

    let mut stream = client.stream_message(&weather_request()).await.unwrap();
    let mut yielded = 0;
    while stream.next().await.unwrap().is_some() {
        yielded += 1;
    }
    let error = stream.finish().await.unwrap_err();

    match error.kind() {
        StreamErrorKind::InvalidToolInput {
            index,
            id,
            name,
            partial_json,
            ..
        } => {
            assert_eq!(*index, 2);
            assert_eq!(id.as_deref(), Some("toolu_abc123"));
            assert_eq!(name.as_deref(), Some("get_weather"));
            assert_eq!(partial_json, "{\"location\": \"Paris\"");
        }
        other => panic!("expected an invalid tool input, got {other:?}"),
    }
    assert!(!error.is_transient());
    assert_eq!(error.updates_yielded(), yielded);
    assert_eq!(error.partial().text, "Let me check the weather.");
    assert_eq!(error.partial().stop_reason, Some(StopReason::ToolUse));
    assert_eq!(error.partial().usage.unwrap().output_tokens, 87);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn error_status_before_the_stream_follows_the_retry_policy() {
    let server = MockServer::start().await;
    serve_in_order(
        &server,
        vec![
            ResponseTemplate::new(529).set_body_raw(ERROR_OVERLOADED, "application/json"),
            ResponseTemplate::new(529)
                .set_body_raw(ERROR_OVERLOADED, "application/json")
                .insert_header("retry-after", "3"),
            sse(STREAM_TEXT),
        ],
    )
    .await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let (shown, _, response) = read_all(&client, &basic_request()).await;

    assert_eq!(shown, "Hi! My name is Claude.");
    assert_eq!(response, decode(MESSAGE_SUCCESS));
    assert_eq!(
        sleeper.waits(),
        [Duration::from_millis(100), Duration::from_secs(3)]
    );
}

#[tokio::test]
async fn error_status_that_cannot_be_retried_is_the_usual_api_error() {
    let server = MockServer::start().await;
    serve_in_order(
        &server,
        vec![ResponseTemplate::new(400).set_body_raw(ERROR_INVALID_REQUEST, "application/json")],
    )
    .await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let error = client.stream_message(&basic_request()).await.unwrap_err();

    assert!(matches!(error, Error::Api { status: 400, .. }), "{error:?}");
    assert_eq!(error.error_type(), Some("invalid_request_error"));
    assert_eq!(error.attempts(), 1);
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn failure_before_message_start_is_retried_then_the_stream_is_returned() {
    let server = MockServer::start().await;
    serve_in_order(
        &server,
        vec![
            // An overload reported after the 200.
            sse(OVERLOADED_EVENT),
            // A body that ends before anything.
            sse(": connected\n\nevent: ping\ndata: {\"type\": \"ping\"}\n\n"),
            sse(STREAM_TEXT),
        ],
    )
    .await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let (shown, _, response) = read_all(&client, &basic_request()).await;

    assert_eq!(shown, "Hi! My name is Claude.");
    assert_eq!(response, decode(MESSAGE_SUCCESS));
    assert_eq!(
        sleeper.waits(),
        [Duration::from_millis(100), Duration::from_millis(200)]
    );
}

#[tokio::test]
async fn failure_before_message_start_on_every_attempt_is_a_stream_error_with_its_attempts() {
    let server = MockServer::start().await;
    serve_in_order(
        &server,
        vec![
            sse(OVERLOADED_EVENT).insert_header("request-id", "req_1"),
            sse(OVERLOADED_EVENT).insert_header("request-id", "req_2"),
        ],
    )
    .await;
    let (client, sleeper) = client(&server.uri(), exact_policy(2));

    let error = client.stream_message(&basic_request()).await.unwrap_err();

    let Error::Stream { source, attempts } = &error else {
        panic!("expected a stream error, got {error:?}");
    };
    assert_eq!(*attempts, 2);
    assert!(source.nothing_yielded());
    assert!(source.is_transient());
    assert_eq!(source.partial().id, None);
    // The event has no request id of its own: the one of the response is
    // reported.
    assert!(
        matches!(source.kind(), StreamErrorKind::Api { request_id, .. } if request_id.as_deref() == Some("req_2")),
        "{source:?}"
    );
    assert!(error.was_retried());
    assert_eq!(error.status(), None);
    assert_eq!(error.error_type(), Some("overloaded_error"));
    assert_eq!(sleeper.waits(), [Duration::from_millis(100)]);
}

#[tokio::test]
async fn failure_before_message_start_that_cannot_clear_is_not_retried() {
    for body in [
        INVALID_REQUEST_EVENT.to_owned(),
        // A `message_start` this crate cannot read.
        "event: message_start\ndata: {\"type\": \"message_start\"}\n\n".to_owned(),
    ] {
        let server = MockServer::start().await;
        serve_in_order(&server, vec![sse(&body)]).await;
        let (client, sleeper) = client(&server.uri(), exact_policy(3));

        let error = client.stream_message(&basic_request()).await.unwrap_err();

        assert!(
            matches!(&error, Error::Stream { attempts: 1, source } if !source.is_transient()),
            "{error:?}"
        );
        assert!(sleeper.waits().is_empty());
    }
}

#[tokio::test]
async fn error_event_in_the_middle_of_a_stream_is_returned_and_never_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(sse(STREAM_ERROR_MIDWAY).insert_header("request-id", "req_midway"))
        .mount(&server)
        .await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    // The stream starts: `message_start` came.
    let mut stream = client.stream_message(&basic_request()).await.unwrap();
    assert_eq!(stream.request_id(), Some("req_midway"));
    let mut shown = String::new();
    let error = loop {
        match stream.next().await {
            Ok(Some(update)) => shown.push_str(update.live_text().unwrap()),
            Ok(None) => panic!("the stream cannot complete"),
            Err(error) => break error,
        }
    };

    // The spectators have read this much: the caller knows it, and knows
    // that the client did not send the request again.
    assert_eq!(shown, "The checkout pods are crash-loo");
    assert!(
        matches!(
            error.kind(),
            StreamErrorKind::Api { error_type, message, request_id }
                if error_type.as_deref() == Some("overloaded_error")
                    && message == "Overloaded"
                    && request_id.as_deref() == Some("req_midway")
        ),
        "{error:?}"
    );
    assert!(error.is_transient());
    assert!(!error.nothing_yielded());
    assert_eq!(error.updates_yielded(), 2);
    assert_eq!(error.partial().text, "The checkout pods are crash-loo");
    assert_eq!(error.partial().id.as_deref(), Some("msg_01Eq9w938a90dw8u"));
    assert_eq!(error.partial().usage.unwrap().input_tokens, 412);
    assert_eq!(
        error.to_string(),
        "Claude API error in the stream (overloaded_error): Overloaded"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    assert!(sleeper.waits().is_empty());

    // The stream stays closed.
    let again = stream.next().await.unwrap_err();
    assert!(matches!(again.kind(), StreamErrorKind::Incomplete));
    let finished = stream.finish().await.unwrap_err();
    assert!(matches!(finished.kind(), StreamErrorKind::Incomplete));
}

#[tokio::test]
async fn error_event_after_message_start_with_nothing_yielded_says_so() {
    let start_only = STREAM_TEXT
        .split("event: content_block_start")
        .next()
        .unwrap();
    let server = serving(&format!("{start_only}{OVERLOADED_EVENT}")).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let mut stream = client.stream_message(&basic_request()).await.unwrap();
    let error = stream.next().await.unwrap_err();

    // The client does not retry after `message_start`; the caller can, at
    // no risk of showing anything twice.
    assert!(error.nothing_yielded());
    assert!(error.is_transient());
    assert_eq!(
        error.partial().id.as_deref(),
        Some("msg_013Zva2CMHLNnXjNJJKqJ2EF")
    );
    assert_eq!(error.partial().text, "");
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn body_that_ends_before_message_stop_is_incomplete_and_never_retried() {
    let server = serving(STREAM_CUT).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let mut stream = client.stream_message(&basic_request()).await.unwrap();
    let mut shown = String::new();
    let error = loop {
        match stream.next().await {
            Ok(Some(update)) => shown.push_str(update.live_text().unwrap_or_default()),
            Ok(None) => panic!("the stream cannot complete"),
            Err(error) => break error,
        }
    };

    assert!(
        matches!(error.kind(), StreamErrorKind::Incomplete),
        "{error:?}"
    );
    assert!(error.is_transient());
    assert_eq!(shown, "The checkout pods are crash-loo");
    assert_eq!(error.partial().text, shown);
    // The thinking block was complete; the text block was not.
    assert_eq!(error.partial().content.len(), 1);
    assert_eq!(error.updates_yielded(), 3);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn updates_are_yielded_while_the_rest_of_the_body_is_still_to_come() {
    let (first_half, second_half) = STREAM_TEXT.split_at(STREAM_TEXT.find(" Claude.").unwrap());
    let go_on = Arc::new(Notify::new());
    let server = RawServer::start(vec![vec![
        send(first_half),
        Action::WaitFor(go_on.clone()),
        send(second_half),
        Action::End,
    ]])
    .await;
    let (client, _) = client(&server.base_url, RetryPolicy::none());

    let mut stream = client.stream_message(&basic_request()).await.unwrap();
    assert_eq!(stream.request_id(), Some("req_raw"));
    // The server holds the end of the body back until it is told to go on:
    // these updates can only come from what was already sent.
    assert_eq!(
        stream.next().await.unwrap().unwrap().live_text(),
        Some("Hi")
    );
    assert_eq!(
        stream.next().await.unwrap().unwrap().live_text(),
        Some("! My name is")
    );
    assert_eq!(stream.partial().text, "Hi! My name is");

    go_on.notify_one();
    assert_eq!(
        stream.next().await.unwrap().unwrap().live_text(),
        Some(" Claude.")
    );
    assert_eq!(stream.finish().await.unwrap(), decode(MESSAGE_SUCCESS));
}

#[tokio::test]
async fn body_delivered_in_small_pieces_gives_the_same_response() {
    // Seven bytes at a time: events, lines and the two-byte `°` are cut
    // across network reads.
    let pieces: Vec<Action> = STREAM_TOOL_FINAL
        .as_bytes()
        .chunks(7)
        .map(|piece| Action::Send(piece.to_vec()))
        .chain([Action::End])
        .collect();
    let server = RawServer::start(vec![pieces]).await;
    let (client, _) = client(&server.base_url, RetryPolicy::none());

    let (shown, _, response) = read_all(&client, &weather_request()).await;

    assert_eq!(shown, "It is 72°F and sunny in Paris right now.");
    assert_eq!(response, decode(MESSAGE_TOOL_FINAL));
}

#[tokio::test]
async fn connection_cut_in_the_middle_of_a_stream_is_a_transport_error_and_is_not_retried() {
    let cut_at = STREAM_TOOL_USE.find(" the weather").unwrap();
    // No `End`: the server closes the connection in the middle of the body.
    let server = RawServer::start(vec![
        vec![send(&STREAM_TOOL_USE[..cut_at])],
        vec![send(STREAM_TOOL_USE), Action::End],
    ])
    .await;
    let (client, sleeper) = client(&server.base_url, exact_policy(3));

    let mut stream = client.stream_message(&weather_request()).await.unwrap();
    let mut shown = String::new();
    let error = loop {
        match stream.next().await {
            Ok(Some(update)) => shown.push_str(update.live_text().unwrap_or_default()),
            Ok(None) => panic!("the stream cannot complete"),
            Err(error) => break error,
        }
    };

    assert!(
        matches!(error.kind(), StreamErrorKind::Transport(_)),
        "{error:?}"
    );
    assert!(error.is_transient());
    assert!(!error.nothing_yielded());
    assert_eq!(shown, "Let me check");
    assert_eq!(error.partial().text, "Let me check");
    assert_eq!(error.partial().id.as_deref(), Some("msg_01Aq9w938a90dw8q"));
    assert!(std::error::Error::source(&error).is_some());
    // One connection: the second script was never asked for.
    assert_eq!(server.connections(), 1);
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn connection_cut_before_message_start_is_retried() {
    let server = RawServer::start(vec![
        vec![send(": connected\n\n")],
        vec![send(STREAM_TEXT), Action::End],
    ])
    .await;
    let (client, sleeper) = client(&server.base_url, exact_policy(3));

    let (shown, _, response) = read_all(&client, &basic_request()).await;

    assert_eq!(shown, "Hi! My name is Claude.");
    assert_eq!(response, decode(MESSAGE_SUCCESS));
    assert_eq!(server.connections(), 2);
    assert_eq!(sleeper.waits(), [Duration::from_millis(100)]);
}

#[tokio::test]
async fn stream_longer_than_the_timeout_completes_as_long_as_it_keeps_coming() {
    // Ten pieces 150 ms apart: longer than the one-second timeout in total,
    // never more than a fraction of it between two pieces.
    let size = STREAM_TOOL_USE.len().div_ceil(10);
    let mut script = Vec::new();
    for piece in STREAM_TOOL_USE.as_bytes().chunks(size) {
        script.push(Action::Pause(Duration::from_millis(150)));
        script.push(Action::Send(piece.to_vec()));
    }
    script.push(Action::End);
    let server = RawServer::start(vec![script]).await;
    let client = Client::builder(&server.base_url, API_KEY)
        .retry_policy(RetryPolicy::none())
        .timeout(Duration::from_secs(1))
        .build()
        .unwrap();

    let started = Instant::now();
    let (_, _, response) = read_all(&client, &weather_request()).await;

    assert!(started.elapsed() >= Duration::from_millis(1500));
    assert_eq!(response, decode(MESSAGE_TOOL_USE));
}

#[tokio::test]
async fn stream_that_goes_silent_fails_with_an_idle_timeout_and_is_not_retried() {
    let cut_at = STREAM_TEXT.find(" Claude.").unwrap();
    let server = RawServer::start(vec![
        vec![
            send(&STREAM_TEXT[..cut_at]),
            Action::Pause(Duration::from_secs(30)),
        ],
        vec![send(STREAM_TEXT), Action::End],
    ])
    .await;
    let client = Client::builder(&server.base_url, API_KEY)
        .retry_policy(exact_policy(3))
        .timeout(Duration::from_secs(30))
        .stream_idle_timeout(Duration::from_millis(200))
        .sleeper(Arc::new(RecordingSleeper::default()))
        .build()
        .unwrap();

    let mut stream = client.stream_message(&basic_request()).await.unwrap();
    let started = Instant::now();
    let mut shown = String::new();
    let error = loop {
        match stream.next().await {
            Ok(Some(update)) => shown.push_str(update.live_text().unwrap_or_default()),
            Ok(None) => panic!("the stream cannot complete"),
            Err(error) => break error,
        }
    };

    assert!(
        matches!(error.kind(), StreamErrorKind::IdleTimeout { timeout } if *timeout == Duration::from_millis(200)),
        "{error:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(error.is_transient());
    assert_eq!(shown, "Hi! My name is");
    assert_eq!(error.partial().text, "Hi! My name is");
    assert_eq!(server.connections(), 1);
}

#[tokio::test]
async fn response_that_never_starts_times_out_and_follows_the_retry_policy() {
    let server = RawServer::silent(2).await;
    let sleeper = Arc::new(RecordingSleeper::default());
    let client = Client::builder(&server.base_url, API_KEY)
        .retry_policy(exact_policy(2))
        .stream_idle_timeout(Duration::from_millis(150))
        .sleeper(sleeper.clone())
        .build()
        .unwrap();

    let error = client.stream_message(&basic_request()).await.unwrap_err();

    match &error {
        Error::Transport { source, attempts } => {
            assert!(source.is_timeout(), "{source:?}");
            assert_eq!(*attempts, 2);
        }
        other => panic!("expected a transport error, got {other:?}"),
    }
    assert_eq!(server.connections(), 2);
    assert_eq!(sleeper.waits(), [Duration::from_millis(100)]);
}

#[tokio::test]
async fn stream_stalled_before_message_start_is_retried_as_an_idle_timeout() {
    let server = RawServer::start(vec![
        vec![
            send(": connected\n\n"),
            Action::Pause(Duration::from_secs(30)),
        ],
        vec![send(STREAM_TEXT), Action::End],
    ])
    .await;
    let sleeper = Arc::new(RecordingSleeper::default());
    let client = Client::builder(&server.base_url, API_KEY)
        .retry_policy(exact_policy(2))
        .stream_idle_timeout(Duration::from_millis(150))
        .sleeper(sleeper.clone())
        .build()
        .unwrap();

    let (shown, _, response) = read_all(&client, &basic_request()).await;

    assert_eq!(shown, "Hi! My name is Claude.");
    assert_eq!(response, decode(MESSAGE_SUCCESS));
    assert_eq!(server.connections(), 2);
    assert_eq!(sleeper.waits(), [Duration::from_millis(100)]);
}

fn assert_send<T: Send>(_: &T) {}

#[tokio::test]
async fn streaming_call_and_its_stream_can_move_between_threads() {
    let server = serving(STREAM_TEXT).await;
    let (client, _) = client(&server.uri(), RetryPolicy::none());
    let request = basic_request();

    // An agent runs its turns in spawned tasks: the futures and the stream
    // have to be `Send`.
    let opening = client.stream_message(&request);
    assert_send(&opening);
    let mut stream = opening.await.unwrap();
    assert_send(&stream);
    {
        let next = stream.next();
        assert_send(&next);
        next.await.unwrap();
    }
    let finishing = stream.finish();
    assert_send(&finishing);
    finishing.await.unwrap();

    let creating = client.create_message(&request);
    assert_send(&creating);
}
