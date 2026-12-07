//! A streamed response of `POST /v1/messages`, read as it arrives.

use std::collections::VecDeque;
use std::time::Duration;

use crate::accumulator::{MessageAccumulator, PartialMessage, StreamUpdate};
use crate::error::{StreamError, StreamErrorKind};
use crate::events::StreamEvent;
use crate::sse::{SseDecoder, SseEvent};
use crate::types::MessagesResponse;

const REQUEST_ID_HEADER: &str = "request-id";

/// From the bytes of a response body to the updates of the message: the
/// server-sent event decoder, the typed events and the accumulator, chained.
///
/// It holds no I/O, so the same bytes give the same updates and the same
/// outcome however they are cut into chunks.
#[derive(Debug, Default)]
pub(crate) struct Pipeline {
    decoder: SseDecoder,
    accumulator: MessageAccumulator,
    /// Updates not yet taken by the caller.
    updates: VecDeque<StreamUpdate>,
    /// What broke the stream. Reported once `updates` is empty, so that the
    /// caller gets everything that came before the failure.
    failure: Option<StreamErrorKind>,
    /// The failure was reported: the stream gives nothing more.
    failed: bool,
}

/// What a [`Pipeline`] has for its caller.
#[derive(Debug)]
pub(crate) enum Step {
    /// The next update of the message.
    Update(StreamUpdate),
    /// The stream is broken. Reported once with its cause, then as
    /// [`StreamErrorKind::Incomplete`].
    Failed(StreamErrorKind),
    /// The message is complete and every update was taken.
    Complete,
    /// More of the body is needed.
    Pending,
}

impl Pipeline {
    /// Decodes the next chunk of the body. Nothing is read past the end of
    /// the message or past a failure.
    pub(crate) fn feed(&mut self, chunk: &[u8]) {
        if self.is_over() {
            return;
        }
        for event in self.decoder.feed(chunk) {
            self.handle(event, false);
        }
    }

    /// The body ended.
    pub(crate) fn end(&mut self) {
        if self.is_over() {
            return;
        }
        if let Some(event) = self.decoder.finish() {
            self.handle(event, true);
        }
        if !self.is_over() {
            self.failure = Some(StreamErrorKind::Incomplete);
        }
    }

    /// Breaks the stream, unless it is already over.
    pub(crate) fn fail(&mut self, kind: StreamErrorKind) {
        if !self.is_over() {
            self.failure = Some(kind);
        }
    }

    /// What is ready for the caller: the updates in order, then the failure
    /// that followed them or the end of the message.
    pub(crate) fn step(&mut self) -> Step {
        if let Some(update) = self.updates.pop_front() {
            return Step::Update(update);
        }
        if let Some(kind) = self.failure.take() {
            self.failed = true;
            return Step::Failed(kind);
        }
        if self.failed {
            return Step::Failed(StreamErrorKind::Incomplete);
        }
        if self.accumulator.is_complete() {
            return Step::Complete;
        }
        Step::Pending
    }

    /// The message is complete or the stream is broken: the rest of the body
    /// does not matter.
    fn is_over(&self) -> bool {
        self.failed || self.failure.is_some() || self.accumulator.is_complete()
    }

    /// `cut` marks the event the body ended in: it may be incomplete.
    fn handle(&mut self, event: SseEvent, cut: bool) {
        if self.is_over() {
            return;
        }
        let event = match StreamEvent::parse(&event) {
            Ok(event) => event,
            // Half an event is the sign of a body that ended early, not of
            // an API that sends events this crate cannot read.
            Err(_) if cut => return,
            Err(kind) => {
                self.failure = Some(kind);
                return;
            }
        };
        if let StreamEvent::Error {
            error_type,
            message,
            request_id,
        } = event
        {
            self.failure = Some(StreamErrorKind::Api {
                error_type,
                message,
                request_id,
            });
            return;
        }
        match self.accumulator.push(event) {
            Ok(Some(update)) => self.updates.push_back(update),
            Ok(None) => {}
            Err(kind) => self.failure = Some(kind),
        }
    }
}

/// A streamed message: the updates as they arrive, then the whole response.
///
/// Returned by [`Client::stream_message`](crate::Client::stream_message) once
/// the message has started. Take the updates with [`MessageStream::next`]
/// until it returns `None`, then the response with [`MessageStream::finish`].
///
/// ```no_run
/// # async fn example(client: claude::Client, request: claude::MessagesRequest)
/// # -> Result<(), Box<dyn std::error::Error>> {
/// let mut stream = client.stream_message(&request).await?;
/// while let Some(update) = stream.next().await? {
///     if let Some(text) = update.live_text() {
///         print!("{text}");
///     }
/// }
/// let response = stream.finish().await?;
/// println!("\n{} output tokens", response.usage.output_tokens);
/// # Ok(())
/// # }
/// ```
///
/// The response is the one a non-streaming call would have returned for the
/// same exchange, complete `usage` included: handle it with
/// [`MessagesResponse::next_step`] in the same way. Text that was already
/// shown does not make a response usable: a response can still end
/// truncated or refused, and its content is then to be discarded.
///
/// A failure ends the stream and is never retried here; see [`StreamError`].
#[derive(Debug)]
pub struct MessageStream {
    response: reqwest::Response,
    pipeline: Pipeline,
    idle_timeout: Duration,
    request_id: Option<String>,
    updates_yielded: usize,
}

impl MessageStream {
    /// Wraps the successful response of a request sent with `stream: true`.
    /// `idle_timeout` is the read timeout the HTTP client was built with.
    pub(crate) fn new(response: reqwest::Response, idle_timeout: Duration) -> Self {
        let request_id = response
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        Self {
            response,
            pipeline: Pipeline::default(),
            idle_timeout,
            request_id,
            updates_yielded: 0,
        }
    }

    /// Reads the stream up to its `message_start` event.
    pub(crate) async fn start(&mut self) -> Result<(), StreamError> {
        while !self.pipeline.accumulator.has_started() {
            // Nothing can be ready before `message_start` but a failure.
            if let Step::Failed(kind) = self.pipeline.step() {
                return Err(self.error(kind));
            }
            self.read().await;
        }
        Ok(())
    }

    /// The next update of the message, `None` once the message is complete.
    ///
    /// Waits for the network when no update is ready. Events that give the
    /// caller nothing (`ping`, empty deltas, fragments of tool input,
    /// signatures, unknown events) are consumed without returning.
    ///
    /// An error ends the stream: it holds everything received so far, and
    /// every later call fails with [`StreamErrorKind::Incomplete`].
    pub async fn next(&mut self) -> Result<Option<StreamUpdate>, StreamError> {
        let update = self.pull().await?;
        if update.is_some() {
            self.updates_yielded += 1;
        }
        Ok(update)
    }

    /// The whole response, once the message is complete.
    ///
    /// Reads the rest of the stream when [`MessageStream::next`] was not
    /// called until `None`; the updates left are dropped, and the response
    /// holds everything they carried.
    ///
    /// Besides the failures of the stream itself, fails with
    /// [`StreamErrorKind::InvalidToolInput`] when the JSON of a tool input
    /// does not parse in a response that is not otherwise truncated or
    /// refused; see [`MessageAccumulator::finish`].
    pub async fn finish(mut self) -> Result<MessagesResponse, StreamError> {
        while self.pull().await?.is_some() {}
        match self.pipeline.accumulator.build() {
            Ok(response) => Ok(response),
            Err(kind) => Err(self.error(kind)),
        }
    }

    /// What was received of the message so far.
    pub fn partial(&self) -> PartialMessage {
        self.pipeline.accumulator.partial()
    }

    /// Id of the request (the `request-id` response header), to quote to
    /// support.
    pub fn request_id(&self) -> Option<&str> {
        self.request_id.as_deref()
    }

    /// [`MessageStream::next`] without counting the update as yielded.
    async fn pull(&mut self) -> Result<Option<StreamUpdate>, StreamError> {
        loop {
            match self.pipeline.step() {
                Step::Update(update) => return Ok(Some(update)),
                Step::Failed(kind) => return Err(self.error(kind)),
                Step::Complete => return Ok(None),
                Step::Pending => self.read().await,
            }
        }
    }

    /// Reads one chunk of the body into the pipeline.
    async fn read(&mut self) {
        match self.response.chunk().await {
            Ok(Some(chunk)) => self.pipeline.feed(&chunk),
            Ok(None) => self.pipeline.end(),
            Err(error) if error.is_timeout() => self.pipeline.fail(StreamErrorKind::IdleTimeout {
                timeout: self.idle_timeout,
            }),
            Err(error) => self.pipeline.fail(StreamErrorKind::Transport(error)),
        }
    }

    /// The error of a failed stream, with what was received and yielded.
    fn error(&self, mut kind: StreamErrorKind) -> StreamError {
        if let StreamErrorKind::Api { request_id, .. } = &mut kind {
            if request_id.is_none() {
                request_id.clone_from(&self.request_id);
            }
        }
        StreamError::new(
            kind,
            self.pipeline.accumulator.partial(),
            self.updates_yielded,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::{NextStep, Truncation};
    use crate::types::StopReason;
    use serde_json::json;

    const STREAM_TEXT: &str = include_str!("../tests/fixtures/stream_text.sse");
    const STREAM_TOOL_USE: &str = include_str!("../tests/fixtures/stream_tool_use.sse");
    const STREAM_TOOL_FINAL: &str = include_str!("../tests/fixtures/stream_tool_final.sse");
    const STREAM_PARALLEL: &str = include_str!("../tests/fixtures/stream_tool_use_parallel.sse");
    const STREAM_UPDATES: &str = include_str!("../tests/fixtures/stream_thinking_updates.sse");
    const STREAM_UNKNOWN: &str = include_str!("../tests/fixtures/stream_unknown.sse");
    const STREAM_ERROR_MIDWAY: &str = include_str!("../tests/fixtures/stream_error_midway.sse");
    const STREAM_CUT: &str = include_str!("../tests/fixtures/stream_cut.sse");
    const STREAM_MAX_TOKENS: &str =
        include_str!("../tests/fixtures/stream_max_tokens_tool_use.sse");

    const MESSAGE_SUCCESS: &str = include_str!("../tests/fixtures/message_success.json");
    const MESSAGE_TOOL_USE: &str = include_str!("../tests/fixtures/message_tool_use.json");
    const MESSAGE_TOOL_FINAL: &str = include_str!("../tests/fixtures/message_tool_final.json");
    const MESSAGE_PARALLEL: &str = include_str!("../tests/fixtures/message_tool_use_parallel.json");
    const MESSAGE_UPDATES: &str = include_str!("../tests/fixtures/message_thinking_updates.json");
    const MESSAGE_FUTURE_FIELDS: &str =
        include_str!("../tests/fixtures/message_future_fields.json");

    const ALL_STREAMS: [(&str, &str); 9] = [
        ("text", STREAM_TEXT),
        ("tool use", STREAM_TOOL_USE),
        ("tool final", STREAM_TOOL_FINAL),
        ("parallel tool use", STREAM_PARALLEL),
        ("thinking updates", STREAM_UPDATES),
        ("unknown", STREAM_UNKNOWN),
        ("error midway", STREAM_ERROR_MIDWAY),
        ("cut", STREAM_CUT),
        ("max tokens in a tool call", STREAM_MAX_TOKENS),
    ];

    /// Everything a caller can observe of a stream.
    #[derive(Debug, PartialEq)]
    struct Outcome {
        /// The updates given before the end or the failure.
        updates: Vec<StreamUpdate>,
        /// The final response, or the debug form of what broke the stream.
        result: Result<MessagesResponse, String>,
        /// What was received, as a failed stream reports it.
        partial: PartialMessage,
    }

    /// Runs `chunks` through the pipeline the way `MessageStream` does: the
    /// updates that are ready are taken after every chunk.
    fn run<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> Outcome {
        let mut pipeline = Pipeline::default();
        let mut updates = Vec::new();
        let mut failure = None;

        let mut drain = |pipeline: &mut Pipeline, failure: &mut Option<StreamErrorKind>| loop {
            match pipeline.step() {
                Step::Update(update) => updates.push(update),
                Step::Failed(kind) => {
                    failure.get_or_insert(kind);
                    return;
                }
                Step::Complete | Step::Pending => return,
            }
        };
        for chunk in chunks {
            pipeline.feed(chunk);
            drain(&mut pipeline, &mut failure);
        }
        pipeline.end();
        drain(&mut pipeline, &mut failure);

        let partial = pipeline.accumulator.partial();
        let result = match failure {
            Some(kind) => Err(format!("{kind:?}")),
            None => pipeline
                .accumulator
                .build()
                .map_err(|kind| format!("{kind:?}")),
        };
        Outcome {
            updates,
            result,
            partial,
        }
    }

    fn run_whole(stream: &str) -> Outcome {
        run([stream.as_bytes()])
    }

    /// A small deterministic generator (xorshift64*), so that the random
    /// splits are the same on every run.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        /// A value in `1..=max`.
        fn up_to(&mut self, max: usize) -> usize {
            1 + (self.next() % max as u64) as usize
        }
    }

    /// Cuts `bytes` into chunks of random sizes, `max` bytes at most.
    fn random_chunks<'a>(bytes: &'a [u8], rng: &mut Rng, max: usize) -> Vec<&'a [u8]> {
        let mut chunks = Vec::new();
        let mut rest = bytes;
        while !rest.is_empty() {
            let (chunk, tail) = rest.split_at(rng.up_to(max).min(rest.len()));
            chunks.push(chunk);
            rest = tail;
        }
        chunks
    }

    fn decode(fixture: &str) -> MessagesResponse {
        serde_json::from_str(fixture).unwrap()
    }

    fn live_text(outcome: &Outcome) -> String {
        outcome
            .updates
            .iter()
            .filter_map(StreamUpdate::live_text)
            .collect()
    }

    #[test]
    fn complete_streams_give_the_response_of_the_non_streaming_call() {
        for (stream, message) in [
            (STREAM_TEXT, MESSAGE_SUCCESS),
            (STREAM_TOOL_USE, MESSAGE_TOOL_USE),
            (STREAM_TOOL_FINAL, MESSAGE_TOOL_FINAL),
            (STREAM_PARALLEL, MESSAGE_PARALLEL),
            (STREAM_UPDATES, MESSAGE_UPDATES),
            (STREAM_UNKNOWN, MESSAGE_FUTURE_FIELDS),
        ] {
            assert_eq!(run_whole(stream).result, Ok(decode(message)));
        }
    }

    #[test]
    fn every_fixture_gives_the_same_outcome_byte_by_byte() {
        for (name, stream) in ALL_STREAMS {
            let whole = run_whole(stream);
            let byte_by_byte = run(stream.as_bytes().chunks(1));

            assert_eq!(byte_by_byte, whole, "{name}");
        }
    }

    #[test]
    fn every_fixture_gives_the_same_outcome_for_random_splits() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for (name, stream) in ALL_STREAMS {
            let whole = run_whole(stream);
            for max in [2, 3, 7, 16, 64, 300, 1500] {
                for round in 0..20 {
                    let chunks = random_chunks(stream.as_bytes(), &mut rng, max);
                    assert_eq!(
                        run(chunks),
                        whole,
                        "{name}, chunks of at most {max} bytes, round {round}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_fixture_gives_the_same_outcome_with_crlf_and_cr_line_breaks() {
        let mut rng = Rng(0x0123_4567_89AB_CDEF);
        for (name, stream) in ALL_STREAMS {
            let whole = run_whole(stream);
            for line_break in ["\r\n", "\r"] {
                let converted = stream.replace('\n', line_break);
                assert_eq!(run_whole(&converted), whole, "{name} with {line_break:?}");
                assert_eq!(
                    run(converted.as_bytes().chunks(1)),
                    whole,
                    "{name} with {line_break:?}, byte by byte"
                );
                for round in 0..20 {
                    let chunks = random_chunks(converted.as_bytes(), &mut rng, 5);
                    assert_eq!(
                        run(chunks),
                        whole,
                        "{name} with {line_break:?}, round {round}"
                    );
                }
            }
        }
    }

    #[test]
    fn text_is_given_in_order_and_adds_up_to_the_text_of_the_response() {
        for stream in [STREAM_TEXT, STREAM_TOOL_FINAL, STREAM_UNKNOWN] {
            let outcome = run(stream.as_bytes().chunks(1));

            assert_eq!(live_text(&outcome), outcome.result.unwrap().text());
        }
        // A character of several bytes is never given in halves.
        assert_eq!(
            live_text(&run(STREAM_TOOL_FINAL.as_bytes().chunks(1))),
            "It is 72\u{b0}F and sunny in Paris right now."
        );
    }

    #[test]
    fn progress_updates_are_given_as_thinking_text_before_their_tool_call() {
        let outcome = run_whole(STREAM_UPDATES);

        let kinds: Vec<_> = outcome
            .updates
            .iter()
            .map(|update| match update {
                StreamUpdate::Text { .. } => "text".to_owned(),
                StreamUpdate::Thinking { index, .. } => format!("thinking {index}"),
                StreamUpdate::Block { index, block } => {
                    format!("block {index} {}", block.block_type().unwrap())
                }
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "block 0 thinking",
                "thinking 1",
                "thinking 1",
                "block 1 thinking",
                "block 2 tool_use",
            ]
        );
        assert_eq!(
            live_text(&outcome),
            "Confirmed the retry path never refreshes the expired token. \
             Editing auth.py to add the refresh call."
        );

        // The tool input, whose fragments cut a JSON escape in two, comes
        // whole with its block.
        let Some(StreamUpdate::Block { block, .. }) = outcome.updates.last() else {
            panic!("expected a block, got {:?}", outcome.updates.last());
        };
        assert_eq!(
            block.as_tool_use().unwrap().input,
            json!({
                "path": "auth.py",
                "content": "def refresh(token):\n    return token.renew()  # 1h \u{2192} 24h\n"
            })
        );
    }

    #[test]
    fn error_event_fails_the_stream_after_the_updates_that_came_before_it() {
        let outcome = run_whole(STREAM_ERROR_MIDWAY);

        assert_eq!(live_text(&outcome), "The checkout pods are crash-loo");
        assert_eq!(
            outcome.result,
            Err(
                r#"Api { error_type: Some("overloaded_error"), message: "Overloaded", request_id: None }"#
                    .to_owned()
            )
        );
        assert_eq!(outcome.partial.id.as_deref(), Some("msg_01Eq9w938a90dw8u"));
        assert_eq!(outcome.partial.text, "The checkout pods are crash-loo");
        assert!(outcome.partial.content.is_empty());
        assert_eq!(outcome.partial.usage.unwrap().input_tokens, 412);
    }

    #[test]
    fn failure_is_reported_once_then_the_stream_stays_closed() {
        let mut pipeline = Pipeline::default();
        pipeline.feed(STREAM_ERROR_MIDWAY.as_bytes());

        assert!(matches!(pipeline.step(), Step::Update(_)));
        assert!(matches!(pipeline.step(), Step::Update(_)));
        assert!(matches!(
            pipeline.step(),
            Step::Failed(StreamErrorKind::Api { .. })
        ));
        // Nothing revives it: neither more bytes, nor the end of the body,
        // nor another failure.
        pipeline.feed(STREAM_TEXT.as_bytes());
        pipeline.end();
        pipeline.fail(StreamErrorKind::Protocol("late".to_owned()));
        assert!(matches!(
            pipeline.step(),
            Step::Failed(StreamErrorKind::Incomplete)
        ));
        assert!(matches!(
            pipeline.step(),
            Step::Failed(StreamErrorKind::Incomplete)
        ));
    }

    #[test]
    fn stream_cut_in_the_middle_of_an_event_is_incomplete() {
        let outcome = run_whole(STREAM_CUT);

        assert_eq!(outcome.result, Err("Incomplete".to_owned()));
        // The half event is dropped; what came whole was given.
        assert_eq!(live_text(&outcome), "The checkout pods are crash-loo");
        assert_eq!(outcome.partial.text, "The checkout pods are crash-loo");
        assert_eq!(outcome.partial.content.len(), 1);
        assert_eq!(outcome.partial.content[0].block_type(), Some("thinking"));
    }

    #[test]
    fn body_cut_anywhere_before_the_end_is_incomplete_and_never_a_decode_error() {
        for (name, stream) in [("tool use", STREAM_TOOL_USE), ("unknown", STREAM_UNKNOWN)] {
            // The message is whole once the data of `message_stop` is.
            let whole_at = stream.rfind(r#"{"type":"message_stop"}"#).unwrap()
                + r#"{"type":"message_stop"}"#.len();
            let complete = run_whole(stream);
            assert!(complete.result.is_ok(), "{name}");

            for length in 0..stream.len() {
                if !stream.is_char_boundary(length) {
                    continue;
                }
                let outcome = run_whole(&stream[..length]);
                if length < whole_at {
                    assert_eq!(
                        outcome.result,
                        Err("Incomplete".to_owned()),
                        "{name} cut at {length}"
                    );
                } else {
                    assert_eq!(outcome, complete, "{name} cut at {length}");
                }
            }
        }
    }

    #[test]
    fn last_event_without_its_blank_line_completes_the_message() {
        for (name, stream) in ALL_STREAMS {
            let whole = run_whole(stream);
            let trimmed = stream.trim_end_matches('\n');

            assert_eq!(run_whole(trimmed), whole, "{name}");
            assert_eq!(run(trimmed.as_bytes().chunks(1)), whole, "{name}");
        }
    }

    #[test]
    fn empty_body_is_incomplete() {
        let outcome = run_whole("");

        assert_eq!(outcome.result, Err("Incomplete".to_owned()));
        assert_eq!(outcome.partial, PartialMessage::default());
        assert!(outcome.updates.is_empty());
    }

    #[test]
    fn error_event_before_the_message_fails_without_anything_received() {
        let outcome = run_whole(concat!(
            "event: error\n",
            "data: {\"type\": \"error\", \"error\": {\"type\": \"overloaded_error\", ",
            "\"message\": \"Overloaded\"}}\n\n",
        ));

        assert!(outcome.result.unwrap_err().starts_with("Api {"));
        assert_eq!(outcome.partial, PartialMessage::default());
    }

    #[test]
    fn known_event_that_cannot_be_decoded_fails_the_stream() {
        let outcome = run_whole(&STREAM_TEXT.replace(
            r#""delta":{"type":"text_delta","text":" Claude."}"#,
            r#""delta":{"type":"text_delta"}"#,
        ));

        assert!(
            outcome.result.as_ref().unwrap_err().starts_with("Decode {"),
            "{:?}",
            outcome.result
        );
        // The text that came before the broken event was given.
        assert_eq!(live_text(&outcome), "Hi! My name is");
    }

    #[test]
    fn event_out_of_order_fails_the_stream() {
        let outcome =
            run_whole(&STREAM_TEXT.replace(r#""index":0,"delta""#, r#""index":4,"delta""#));

        assert_eq!(
            outcome.result,
            Err(r#"Protocol("delta for content block 4, which never started")"#.to_owned())
        );
    }

    #[test]
    fn nothing_is_read_past_the_end_of_the_message() {
        let whole = run_whole(STREAM_TEXT);
        let with_garbage = format!(
            "{STREAM_TEXT}event: content_block_delta\ndata: not json\n\n{STREAM_ERROR_MIDWAY}"
        );

        assert_eq!(run_whole(&with_garbage), whole);
        assert_eq!(run(with_garbage.as_bytes().chunks(1)), whole);
    }

    #[test]
    fn max_tokens_inside_a_tool_call_ends_as_a_truncated_response() {
        let outcome = run(STREAM_MAX_TOKENS.as_bytes().chunks(1));

        let response = outcome.result.unwrap();
        assert_eq!(response.stop_reason, Some(StopReason::MaxTokens));
        assert_eq!(
            response.next_step(),
            NextStep::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: true
            }
        );
        assert_eq!(
            response.tool_calls().next().unwrap().input,
            json!("{\"location\": \"San Fra")
        );
        assert_eq!(response.usage.output_tokens, 24);
    }

    #[test]
    fn invalid_tool_input_in_a_usable_response_fails_at_the_end() {
        let stream =
            STREAM_TOOL_USE.replace(r#""partial_json":"is\"}""#, r#""partial_json":"is\"""#);

        let outcome = run_whole(&stream);

        // The text was given; the response is refused as a whole.
        assert_eq!(live_text(&outcome), "Let me check the weather.");
        let error = outcome.result.unwrap_err();
        assert!(error.starts_with("InvalidToolInput {"), "{error}");
        assert!(error.contains(r#"id: Some("toolu_abc123")"#), "{error}");
        assert!(error.contains(r#"name: Some("get_weather")"#), "{error}");
    }

    #[test]
    fn unknown_events_and_comments_change_nothing() {
        let outcome = run_whole(STREAM_UNKNOWN);

        assert_eq!(live_text(&outcome), "Before. After.");
        let response = outcome.result.unwrap();
        assert_eq!(
            response.stop_reason,
            Some(StopReason::Unknown("quantum_decoherence".to_owned()))
        );
        assert!(matches!(response.next_step(), NextStep::Unsupported { .. }));
    }
}
