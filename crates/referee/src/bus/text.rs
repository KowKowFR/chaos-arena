//! The reasoning text waiting to become `agent.text` events.
//!
//! Agents send their reasoning as deltas, many per second. [`TextBatches`]
//! glues the deltas of one side of one round together until the batch is
//! [taken](TextBatches::take_due): it holds no clock and does no I/O, the
//! writer of the bus gives it the time and stores what it hands back.

use std::time::Duration;

use common::{RoundId, Side, Timestamp};
use tokio::time::Instant;

/// The text one side of one round produced during one window: the content of
/// one `agent.text` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Batch {
    pub(super) round_id: RoundId,
    pub(super) side: Side,
    /// When the first delta of the batch arrived: the `at` of the event.
    pub(super) at: Timestamp,
    pub(super) text: String,
    /// When the window of the batch ends.
    due: Instant,
}

/// The batches being filled, oldest first.
///
/// A game has two sides and one round at a time, so there are seldom more
/// than two batches: a vector searched in order is enough, and it keeps the
/// order in which the batches began.
#[derive(Debug)]
pub(super) struct TextBatches {
    window: Duration,
    max_bytes: usize,
    pending: Vec<Batch>,
}

impl TextBatches {
    /// `window` is how long a batch collects text after its first delta;
    /// `max_bytes` is the most text one batch holds (at least one character).
    pub(super) fn new(window: Duration, max_bytes: usize) -> Self {
        Self {
            window,
            // Room for any single character, so a batch can always progress.
            max_bytes: max_bytes.max(4),
            pending: Vec::new(),
        }
    }

    /// Adds `delta` to the batch of `side` in `round_id`, opening one whose
    /// window starts at `now` when the side has none.
    ///
    /// Returns the batches that reached `max_bytes`, in order: they are
    /// complete and must be stored at once. A delta larger than the room left
    /// is cut on a character boundary and continues in a new batch.
    pub(super) fn push(
        &mut self,
        round_id: RoundId,
        side: Side,
        delta: &str,
        now: Instant,
        at: Timestamp,
    ) -> Vec<Batch> {
        let mut full = Vec::new();
        let mut rest = delta;
        while !rest.is_empty() {
            let index = self.index_or_open(round_id, side, now, at);
            let batch = &mut self.pending[index];
            let room = self.max_bytes - batch.text.len();
            let cut = floor_char_boundary(rest, room);
            batch.text.push_str(&rest[..cut]);
            rest = &rest[cut..];
            if batch.text.len() == self.max_bytes || !rest.is_empty() {
                full.push(self.pending.remove(index));
            }
        }
        full
    }

    /// When the oldest window ends; `None` when nothing is waiting.
    pub(super) fn next_due(&self) -> Option<Instant> {
        self.pending.iter().map(|batch| batch.due).min()
    }

    /// Removes and returns the batches whose window has ended at `now`, in
    /// the order they began.
    pub(super) fn take_due(&mut self, now: Instant) -> Vec<Batch> {
        self.take(|batch| batch.due <= now)
    }

    /// Removes and returns the batches of both sides of `round_id`, in the
    /// order they began.
    pub(super) fn take_round(&mut self, round_id: RoundId) -> Vec<Batch> {
        self.take(|batch| batch.round_id == round_id)
    }

    /// Removes and returns every batch, in the order they began.
    pub(super) fn take_all(&mut self) -> Vec<Batch> {
        std::mem::take(&mut self.pending)
    }

    fn take(&mut self, mut wanted: impl FnMut(&Batch) -> bool) -> Vec<Batch> {
        let (taken, kept) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|batch| wanted(batch));
        self.pending = kept;
        taken
    }

    fn index_or_open(
        &mut self,
        round_id: RoundId,
        side: Side,
        now: Instant,
        at: Timestamp,
    ) -> usize {
        let found = self
            .pending
            .iter()
            .position(|batch| batch.round_id == round_id && batch.side == side);
        found.unwrap_or_else(|| {
            self.pending.push(Batch {
                round_id,
                side,
                at,
                text: String::new(),
                due: now + self.window,
            });
            self.pending.len() - 1
        })
    }
}

/// The largest index not above `max` that does not cut a character of `text`.
fn floor_char_boundary(text: &str, max: usize) -> usize {
    if max >= text.len() {
        return text.len();
    }
    let mut index = max;
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Batches for the tests of the other modules of the bus.
#[cfg(test)]
pub(super) mod testing {
    use common::{RoundId, Side};
    use tokio::time::Instant;

    use super::Batch;

    /// A batch of `side` in `round_id` holding `text`.
    pub(in crate::bus) fn batch(round_id: RoundId, side: Side, text: &str) -> Batch {
        Batch {
            round_id,
            side,
            at: crate::bus::testing::at("2026-12-07T14:45:08Z"),
            text: text.to_owned(),
            due: Instant::now(),
        }
    }
}

#[cfg(test)]
mod tests {
    use sqlx::types::Uuid;

    use super::*;

    const WINDOW: Duration = Duration::from_millis(100);

    fn round(n: u128) -> RoundId {
        RoundId(Uuid::from_u128(n))
    }

    fn at(second: u32) -> Timestamp {
        format!("2026-12-07T14:45:{second:02}Z").parse().unwrap()
    }

    fn batches() -> TextBatches {
        TextBatches::new(WINDOW, 1024)
    }

    fn texts(batches: &[Batch]) -> Vec<(Side, &str)> {
        batches
            .iter()
            .map(|batch| (batch.side, batch.text.as_str()))
            .collect()
    }

    #[test]
    fn deltas_of_one_side_are_glued_until_the_window_of_the_first_one_ends() {
        let start = Instant::now();
        let mut batches = batches();

        let full = batches.push(round(1), Side::Blue, "The p95 ", start, at(1));
        assert!(full.is_empty());
        let later = start + Duration::from_millis(60);
        assert!(batches
            .push(round(1), Side::Blue, "is high.", later, at(2))
            .is_empty());

        assert_eq!(batches.next_due(), Some(start + WINDOW));
        assert!(batches
            .take_due(start + Duration::from_millis(99))
            .is_empty());
        let due = batches.take_due(start + WINDOW);
        assert_eq!(texts(&due), [(Side::Blue, "The p95 is high.")]);
        // The event is dated when the text began.
        assert_eq!(due[0].at, at(1));
        assert_eq!(due[0].round_id, round(1));
        assert_eq!(batches.next_due(), None);
    }

    #[test]
    fn each_side_and_each_round_has_its_own_batch_and_its_own_window() {
        let start = Instant::now();
        let mut batches = batches();

        batches.push(round(1), Side::Blue, "blue", start, at(1));
        let later = start + Duration::from_millis(40);
        batches.push(round(1), Side::Red, "red", later, at(2));
        batches.push(round(2), Side::Blue, "next round", later, at(2));

        assert_eq!(batches.next_due(), Some(start + WINDOW));
        assert_eq!(
            texts(&batches.take_due(start + WINDOW)),
            [(Side::Blue, "blue")]
        );
        assert_eq!(batches.next_due(), Some(later + WINDOW));
        let due = batches.take_due(later + WINDOW);
        assert_eq!(
            texts(&due),
            [(Side::Red, "red"), (Side::Blue, "next round")]
        );
    }

    #[test]
    fn a_new_window_starts_with_the_first_delta_after_a_batch_was_taken() {
        let start = Instant::now();
        let mut batches = batches();
        batches.push(round(1), Side::Blue, "one", start, at(1));
        batches.take_due(start + WINDOW);

        let again = start + Duration::from_millis(250);
        batches.push(round(1), Side::Blue, "two", again, at(3));

        assert_eq!(batches.next_due(), Some(again + WINDOW));
        let due = batches.take_due(again + WINDOW);
        assert_eq!(texts(&due), [(Side::Blue, "two")]);
        assert_eq!(due[0].at, at(3));
    }

    #[test]
    fn take_round_takes_both_sides_of_that_round_only_in_the_order_they_began() {
        let start = Instant::now();
        let mut batches = batches();
        batches.push(round(1), Side::Red, "red", start, at(1));
        batches.push(round(2), Side::Blue, "other round", start, at(1));
        batches.push(round(1), Side::Blue, "blue", start, at(1));
        batches.push(round(1), Side::Red, " again", start, at(1));

        let taken = batches.take_round(round(1));

        assert_eq!(
            texts(&taken),
            [(Side::Red, "red again"), (Side::Blue, "blue")]
        );
        assert_eq!(texts(&batches.take_all()), [(Side::Blue, "other round")]);
        assert!(batches.take_all().is_empty());
    }

    #[test]
    fn a_batch_that_reaches_its_size_is_handed_back_at_once() {
        let start = Instant::now();
        let mut batches = TextBatches::new(WINDOW, 8);

        assert!(batches
            .push(round(1), Side::Blue, "12345", start, at(1))
            .is_empty());
        let full = batches.push(round(1), Side::Blue, "678", start, at(1));

        assert_eq!(texts(&full), [(Side::Blue, "12345678")]);
        assert_eq!(batches.next_due(), None);
    }

    #[test]
    fn a_delta_larger_than_the_room_left_is_cut_and_continues_in_a_new_batch() {
        let start = Instant::now();
        let mut batches = TextBatches::new(WINDOW, 8);
        batches.push(round(1), Side::Blue, "123", start, at(1));

        let later = start + Duration::from_millis(30);
        let full = batches.push(round(1), Side::Blue, "45678abcdefghXY", later, at(2));

        assert_eq!(
            texts(&full),
            [(Side::Blue, "12345678"), (Side::Blue, "abcdefgh")]
        );
        // What is left waits for a window of its own.
        assert_eq!(batches.next_due(), Some(later + WINDOW));
        assert_eq!(texts(&batches.take_all()), [(Side::Blue, "XY")]);
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let start = Instant::now();
        let mut batches = TextBatches::new(WINDOW, 8);

        // Each `é` is two bytes: the fourth one would straddle the limit.
        let full = batches.push(round(1), Side::Blue, "aééééé", start, at(1));

        assert_eq!(texts(&full), [(Side::Blue, "aééé")]);
        assert_eq!(texts(&batches.take_all()), [(Side::Blue, "éé")]);
    }

    #[test]
    fn the_size_limit_always_leaves_room_for_one_character() {
        let start = Instant::now();
        let mut batches = TextBatches::new(WINDOW, 0);

        let full = batches.push(round(1), Side::Blue, "🙂🙂", start, at(1));

        assert_eq!(texts(&full), [(Side::Blue, "🙂"), (Side::Blue, "🙂")]);
        assert!(batches.take_all().is_empty());
    }

    #[test]
    fn floor_char_boundary_stays_inside_the_text() {
        assert_eq!(floor_char_boundary("abc", 10), 3);
        assert_eq!(floor_char_boundary("abc", 2), 2);
        assert_eq!(floor_char_boundary("aé", 2), 1);
        assert_eq!(floor_char_boundary("é", 1), 0);
        assert_eq!(floor_char_boundary("", 0), 0);
    }
}
