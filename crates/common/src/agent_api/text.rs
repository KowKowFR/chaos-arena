//! Reasoning text sent by an agent.

use serde::{Deserialize, Serialize};

/// A piece of an agent's reasoning, the body of
/// `POST /agents/rounds/{id}/text`.
///
/// `text` is a delta: the reasoning of a side in a round is the concatenation
/// of the chunks the referee accepted, in `seq` order. The referee re-emits
/// them as `agent.text` events.
///
/// `seq` numbers the chunks of one side in one round: the first is `1`, each
/// following one is one more. It is what orders the chunks and what makes
/// sending one twice harmless:
///
/// - a `seq` greater than the last one accepted: the text is appended;
/// - a `seq` lower than or equal to the last one accepted: the chunk is a
///   repeat, or it arrives too late; it is dropped and the answer is still a
///   success.
///
/// A gap is accepted: when a chunk is lost for good, its text is missing from
/// the stream and the following chunks still go through. Reasoning text is
/// shown to spectators and decides nothing, so losing a chunk never stops a
/// round.
///
/// ```json
/// { "seq": 3, "text": "The p95 is above 300 ms. Which service is slow?" }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextChunk {
    /// Position of the chunk, starting at 1.
    pub seq: u64,
    /// The text to append. Never empty.
    pub text: String,
}

/// The answer to a [`TextChunk`].
///
/// ```json
/// { "last_seq": 3 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextAck {
    /// The highest `seq` the referee has accepted from this side in this
    /// round, this request included. Greater than the `seq` that was sent
    /// when the chunk arrived too late and was dropped.
    pub last_seq: u64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{TextAck, TextChunk};
    use crate::testing::assert_json;

    #[test]
    fn text_chunk_json() {
        let chunk = TextChunk {
            seq: 3,
            text: "Which service is slow?".to_owned(),
        };

        assert_json(
            &chunk,
            json!({ "seq": 3, "text": "Which service is slow?" }),
        );
    }

    #[test]
    fn text_chunk_needs_a_sequence_number() {
        assert!(serde_json::from_value::<TextChunk>(json!({ "text": "hello" })).is_err());
        assert!(serde_json::from_value::<TextChunk>(json!({ "seq": -1, "text": "x" })).is_err());
    }

    #[test]
    fn text_ack_json() {
        assert_json(&TextAck { last_seq: 3 }, json!({ "last_seq": 3 }));
    }
}
