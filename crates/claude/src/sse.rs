//! Server-sent events: turns the bytes of a response body into events.
//!
//! The decoder follows the event stream format of the HTML standard and does
//! not care how the network cut the body: a chunk can end in the middle of a
//! line, of a UTF-8 character or of a CRLF.

/// One server-sent event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// Value of the `event:` field, `None` when the event has none or an
    /// empty one (the standard then calls the event a `message`).
    pub event: Option<String>,
    /// The `data:` lines of the event, joined with `\n`.
    pub data: String,
}

/// Incremental decoder of a `text/event-stream` body.
///
/// Feed it the body chunk by chunk with [`SseDecoder::feed`] and call
/// [`SseDecoder::finish`] when the body ends. The events are the same however
/// the body is cut into chunks.
///
/// What it implements of the format:
///
/// - lines end with LF, CRLF or a lone CR;
/// - a line starting with `:` is a comment (servers use them as keep-alives);
/// - several `data:` lines make one event whose data holds them joined with
///   `\n`;
/// - one space after the colon of a field is not part of the value, and a
///   line without a colon is a field with an empty value;
/// - a blank line ends the event, and an event without any `data:` line is
///   dropped;
/// - a byte order mark at the very start of the body is skipped;
/// - bytes that are not valid UTF-8 are replaced with U+FFFD.
///
/// The `id:` and `retry:` fields are read and ignored: the Messages API does
/// not use them, and a message stream cannot be resumed.
#[derive(Debug, Clone, Default)]
pub struct SseDecoder {
    /// Bytes of the line being received, without its terminator.
    line: Vec<u8>,
    /// The previous byte was a CR: an LF coming next ends the same line.
    after_cr: bool,
    /// At least one line was completed, so the byte order mark is behind.
    past_first_line: bool,
    /// `event:` field of the event being received.
    event: Option<String>,
    /// `data:` lines of the event being received, each followed by `\n`.
    data: String,
    /// The event being received has at least one `data:` line.
    has_data: bool,
}

impl SseDecoder {
    /// A decoder at the start of a body.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decodes the next chunk of the body and returns the events it
    /// completes, in order. An event that is not finished stays in the
    /// decoder until a later chunk ends it.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut events = Vec::new();
        let mut rest = chunk;

        if self.after_cr {
            if let Some((first, tail)) = rest.split_first() {
                self.after_cr = false;
                if *first == b'\n' {
                    rest = tail;
                }
            }
        }

        while let Some(end) = rest.iter().position(|byte| matches!(byte, b'\n' | b'\r')) {
            self.line.extend_from_slice(&rest[..end]);
            if let Some(event) = self.end_line() {
                events.push(event);
            }
            let terminator = rest[end];
            rest = &rest[end + 1..];
            if terminator == b'\r' {
                match rest.split_first() {
                    Some((b'\n', tail)) => rest = tail,
                    Some(_) => {}
                    // The chunk ends on the CR: the LF may open the next one.
                    None => self.after_cr = true,
                }
            }
        }
        self.line.extend_from_slice(rest);

        events
    }

    /// Ends the body and returns the event it was cut in, if any.
    ///
    /// The standard drops an event that no blank line ended. This decoder
    /// returns it instead, with whatever was received of its last line, so
    /// that the caller decides: a server that closes right after its last
    /// event without the final blank line loses nothing, and a body cut in
    /// the middle of an event yields data that the caller can recognise as
    /// incomplete. The decoder is back at the start of a body afterwards.
    pub fn finish(&mut self) -> Option<SseEvent> {
        if !self.line.is_empty() {
            // A blank line would have been dispatched by `feed`, so this
            // line only adds a field to the pending event.
            self.end_line();
        }
        let event = self.has_data.then(|| self.take_event());
        *self = Self::default();
        event
    }

    /// Handles the line held in `self.line`; returns the event it ends.
    fn end_line(&mut self) -> Option<SseEvent> {
        let bytes = std::mem::take(&mut self.line);
        let mut bytes = bytes.as_slice();
        if !self.past_first_line {
            self.past_first_line = true;
            bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        }

        if bytes.is_empty() {
            if self.has_data {
                return Some(self.take_event());
            }
            // An event without data is dropped, and its type with it.
            self.event = None;
            return None;
        }

        let line = String::from_utf8_lossy(bytes);
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_ref(), ""),
        };
        match field {
            "event" => self.event = (!value.is_empty()).then(|| value.to_owned()),
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
                self.has_data = true;
            }
            // Comments (empty field name), `id`, `retry` and unknown fields.
            _ => {}
        }
        None
    }

    /// The pending event, leaving the decoder ready for the next one.
    fn take_event(&mut self) -> SseEvent {
        let mut data = std::mem::take(&mut self.data);
        if data.ends_with('\n') {
            data.pop();
        }
        self.has_data = false;
        SseEvent {
            event: self.event.take(),
            data,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(event: Option<&str>, data: &str) -> SseEvent {
        SseEvent {
            event: event.map(str::to_owned),
            data: data.to_owned(),
        }
    }

    /// Decodes `body` cut into chunks of `size` bytes, without `finish`.
    fn decode_in_chunks(body: &[u8], size: usize) -> Vec<SseEvent> {
        let mut decoder = SseDecoder::new();
        body.chunks(size)
            .flat_map(|chunk| decoder.feed(chunk))
            .collect()
    }

    #[test]
    fn events_are_split_on_blank_lines() {
        let body = b"event: ping\ndata: {\"type\": \"ping\"}\n\nevent: message_stop\ndata: {}\n\n";

        assert_eq!(
            SseDecoder::new().feed(body),
            [
                event(Some("ping"), "{\"type\": \"ping\"}"),
                event(Some("message_stop"), "{}"),
            ]
        );
    }

    #[test]
    fn every_chunk_size_gives_the_same_events() {
        let body = "event: a\r\ndata: caf\u{e9} \u{1f600}\r\ndata: second\r\n\r\n\
                    : keep-alive\r\n\r\ndata: lone\rdata: cr\r\revent: b\ndata: last\n\n";
        let expected = [
            event(Some("a"), "caf\u{e9} \u{1f600}\nsecond"),
            event(None, "lone\ncr"),
            event(Some("b"), "last"),
        ];

        for size in 1..=body.len() {
            assert_eq!(
                decode_in_chunks(body.as_bytes(), size),
                expected,
                "chunks of {size} byte(s)"
            );
        }
    }

    #[test]
    fn crlf_split_between_two_chunks_is_one_line_break() {
        let mut decoder = SseDecoder::new();

        assert_eq!(decoder.feed(b"data: one\r"), []);
        assert_eq!(decoder.feed(b"\n\r"), [event(None, "one")]);
        // The LF that follows the CR of the blank line is not a second blank
        // line: `two` is still pending.
        assert_eq!(decoder.feed(b"\ndata: two\r\n"), []);
        assert_eq!(decoder.feed(b"\r\n"), [event(None, "two")]);

        // An LF alone in its chunk closes the CRLF; the next LF is a blank
        // line of its own.
        assert_eq!(decoder.feed(b"data: three\r"), []);
        assert_eq!(decoder.feed(b"\n"), []);
        assert_eq!(decoder.feed(b"\n"), [event(None, "three")]);
    }

    #[test]
    fn empty_chunks_change_nothing() {
        let mut decoder = SseDecoder::new();

        assert_eq!(decoder.feed(b"data: one\r"), []);
        assert_eq!(decoder.feed(b""), []);
        assert_eq!(decoder.feed(b"\n\n"), [event(None, "one")]);
        assert_eq!(decoder.feed(b""), []);
    }

    #[test]
    fn multi_line_data_is_joined_with_newlines() {
        let events = SseDecoder::new().feed(b"data: {\ndata:   \"a\": 1\ndata: }\n\n");

        assert_eq!(events, [event(None, "{\n  \"a\": 1\n}")]);
    }

    #[test]
    fn only_one_space_after_the_colon_is_dropped() {
        let events = SseDecoder::new().feed(b"data:no space\n\ndata:  two spaces\n\n");

        assert_eq!(
            events,
            [event(None, "no space"), event(None, " two spaces")]
        );
    }

    #[test]
    fn data_can_be_empty_and_can_hold_colons() {
        let events = SseDecoder::new().feed(b"data\n\ndata:\n\ndata: a: b\n\n");

        assert_eq!(
            events,
            [event(None, ""), event(None, ""), event(None, "a: b")]
        );
    }

    #[test]
    fn comments_and_unknown_fields_are_ignored() {
        let body = b": keep-alive\n\n:\nid: 7\nretry: 3000\nfuture: x\nevent: a\ndata: 1\n\n";

        assert_eq!(SseDecoder::new().feed(body), [event(Some("a"), "1")]);
    }

    #[test]
    fn event_without_data_is_dropped_with_its_type() {
        let events = SseDecoder::new().feed(b"event: orphan\n\ndata: 1\n\n");

        assert_eq!(events, [event(None, "1")]);
    }

    #[test]
    fn last_event_field_wins_and_an_empty_one_clears_the_type() {
        let events =
            SseDecoder::new().feed(b"event: a\nevent: b\ndata: 1\n\nevent: c\nevent\ndata: 2\n\n");

        assert_eq!(events, [event(Some("b"), "1"), event(None, "2")]);
    }

    #[test]
    fn byte_order_mark_is_skipped_only_at_the_start() {
        let mut decoder = SseDecoder::new();
        let mut events = decoder.feed(b"\xEF");
        events.extend(decoder.feed(b"\xBB\xBFdata: 1\n\n\xEF\xBB\xBFdata: 2\n\n"));

        // The second mark is part of an unknown field name: no second event.
        assert_eq!(events, [event(None, "1")]);
    }

    #[test]
    fn invalid_utf8_is_replaced() {
        let events = SseDecoder::new().feed(b"data: a\xFFb\n\n");

        assert_eq!(events, [event(None, "a\u{fffd}b")]);
    }

    #[test]
    fn finish_returns_a_trailing_event_without_its_blank_line() {
        let mut decoder = SseDecoder::new();
        assert_eq!(decoder.feed(b"event: message_stop\ndata: {}\n"), []);
        assert_eq!(decoder.finish(), Some(event(Some("message_stop"), "{}")));

        // Without even the end of its last line.
        let mut decoder = SseDecoder::new();
        assert_eq!(decoder.feed(b"event: message_stop\ndata: {}"), []);
        assert_eq!(decoder.finish(), Some(event(Some("message_stop"), "{}")));
    }

    #[test]
    fn finish_returns_what_was_received_of_a_cut_event() {
        let mut decoder = SseDecoder::new();
        decoder.feed(b"event: content_block_delta\ndata: {\"type\": \"content_blo");

        assert_eq!(
            decoder.finish(),
            Some(event(
                Some("content_block_delta"),
                "{\"type\": \"content_blo"
            ))
        );
    }

    #[test]
    fn finish_returns_nothing_without_pending_data() {
        let mut decoder = SseDecoder::new();
        assert_eq!(decoder.finish(), None);

        decoder.feed(b"data: 1\n\n");
        assert_eq!(decoder.finish(), None);

        decoder.feed(b"event: only-a-type\n: comment");
        assert_eq!(decoder.finish(), None);
    }

    #[test]
    fn finish_resets_the_decoder() {
        let mut decoder = SseDecoder::new();
        decoder.feed(b"event: a\ndata: 1\r");
        decoder.finish();

        // Neither the pending CR nor the type of the previous body remains,
        // and a byte order mark is accepted again.
        assert_eq!(decoder.feed(b"\xEF\xBB\xBFdata: 2\n\n"), [event(None, "2")]);
    }
}
