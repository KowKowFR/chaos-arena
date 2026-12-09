//! Numbering of the reasoning text an agent sends.

use common::agent_api::TextChunk;

/// Collects the text deltas of one side in one round and cuts them into
/// numbered chunks.
///
/// A model streams its text a few characters at a time. Sending each delta on
/// its own would be one request per token, so the agent loop pushes the
/// deltas here and takes a chunk at most once per 100 ms, the pace at which
/// the referee batches text for the live stream.
///
/// The sequencer gives the chunks consecutive `seq` numbers starting at 1,
/// which is what lets the referee order them and drop a chunk it receives
/// twice. Use one sequencer per round: the numbering restarts with each
/// round.
///
/// A chunk that could not be sent is not put back: the next one carries the
/// next number, and the referee accepts the gap.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextSequencer {
    /// Number of chunks taken so far.
    taken: u64,
    /// Text pushed since the last chunk.
    pending: String,
}

impl TextSequencer {
    /// A sequencer with no text, whose first chunk will be number 1.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a delta to the text waiting to be sent.
    pub fn push(&mut self, delta: &str) {
        self.pending.push_str(delta);
    }

    /// Whether no text is waiting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Takes everything pushed since the last chunk as the next chunk, or
    /// `None` when nothing is waiting: an empty chunk is never sent.
    pub fn take_chunk(&mut self) -> Option<TextChunk> {
        if self.pending.is_empty() {
            return None;
        }

        self.taken += 1;
        Some(TextChunk {
            seq: self.taken,
            text: std::mem::take(&mut self.pending),
        })
    }

    /// Numbers `text` after `last_seq`, and the chunks taken next after it.
    ///
    /// For an agent that restarted in the middle of a round: the referee
    /// dropped its first chunk because the round already holds `last_seq`
    /// chunks of an earlier session. The text goes on after them.
    pub fn continue_after(&mut self, last_seq: u64, text: String) -> TextChunk {
        self.taken = last_seq.saturating_add(1);
        TextChunk {
            seq: self.taken,
            text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deltas_are_joined_into_chunks_numbered_from_one() {
        let mut text = TextSequencer::new();

        text.push("The p95 ");
        text.push("is high.");
        let first = text.take_chunk();
        text.push(" Which service?");
        let second = text.take_chunk();

        assert_eq!(
            first,
            Some(TextChunk {
                seq: 1,
                text: "The p95 is high.".to_owned()
            })
        );
        assert_eq!(
            second,
            Some(TextChunk {
                seq: 2,
                text: " Which service?".to_owned()
            })
        );
    }

    #[test]
    fn nothing_waiting_means_no_chunk_and_no_number_spent() {
        let mut text = TextSequencer::new();

        assert!(text.is_empty());
        assert_eq!(text.take_chunk(), None);
        text.push("");
        assert_eq!(text.take_chunk(), None);

        text.push("x");
        assert!(!text.is_empty());
        assert_eq!(text.take_chunk().map(|chunk| chunk.seq), Some(1));
        assert!(text.is_empty());
    }

    #[test]
    fn the_numbering_continues_after_the_chunks_of_an_earlier_session() {
        let mut text = TextSequencer::new();
        text.push("After the restart.");
        let dropped = text.take_chunk().unwrap();

        let again = text.continue_after(3, dropped.text);
        text.push(" More.");

        assert_eq!(
            again,
            TextChunk {
                seq: 4,
                text: "After the restart.".to_owned(),
            }
        );
        assert_eq!(text.take_chunk().map(|chunk| chunk.seq), Some(5));
    }
}
