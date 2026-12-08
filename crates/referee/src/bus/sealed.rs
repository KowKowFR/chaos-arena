//! Red's reasoning, kept out of the stream until its round is finished.
//!
//! Red's model writes its plan in its reasoning: the target, the fault, why.
//! That is the answer sheet of the round, and the stream is public. So the
//! writer of the bus does not store Red's batches of a round that is not
//! over: it hands them to [`SealedText`], which keeps them, in order, until
//! the event that ends the round is about to be stored. They are stored right
//! before it, each with the instant its text began, and from then on Red's
//! text of that round is stored like Blue's.
//!
//! A round is over once the bus stored its end (`round.phase` to `finished`,
//! or `round.finished`), or once another round opened after it: rounds are
//! played one at a time. A round the bus knows nothing about (the round being
//! played when the referee restarted) is not over.

use std::collections::VecDeque;

use common::{RoundId, Side};

use super::text::Batch;

/// Rounds remembered as over. Text only comes for the round being played,
/// so a few would do; the others are margin.
const REMEMBERED_ROUNDS: usize = 64;

/// What [`SealedText::hold`] did with a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hold {
    /// The batch is kept until its round is over.
    Held,
    /// The round already holds as much text as it may: the batch is dropped.
    /// `first` is true for the first batch of the round dropped this way.
    Dropped { first: bool },
}

/// What was held for one round.
#[derive(Debug)]
pub(super) struct Held {
    pub(super) round_id: RoundId,
    pub(super) batches: Vec<Batch>,
    /// Bytes of text in `batches`.
    pub(super) bytes: usize,
    /// Bytes dropped because the round held too much already.
    pub(super) dropped: usize,
}

/// Red's batches of the rounds that are not over, and what is known of the
/// rounds that are.
#[derive(Debug)]
pub(super) struct SealedText {
    /// Most text held for one round, in bytes.
    max_bytes: usize,
    /// One entry per round that holds text, in the order they began holding.
    held: Vec<Held>,
    /// Rounds known to be over, the latest at the end.
    over: VecDeque<RoundId>,
    /// The round of the latest `round.opened` the bus stored.
    current: Option<RoundId>,
}

impl SealedText {
    /// `max_bytes` is the most text held for one round; what comes beyond it
    /// is dropped.
    pub(super) fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            held: Vec::new(),
            over: VecDeque::new(),
            current: None,
        }
    }

    /// Most text held for one round, in bytes.
    pub(super) fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Whether text of `side` in `round_id` must be held: Red's, until its
    /// round is over.
    pub(super) fn seals(&self, round_id: RoundId, side: Side) -> bool {
        side == Side::Red && !self.over.contains(&round_id)
    }

    /// Keeps `batch` until its round is over, or drops it when the round
    /// already holds [`max_bytes`](Self::new).
    pub(super) fn hold(&mut self, batch: Batch) -> Hold {
        let index = match self.position(batch.round_id) {
            Some(index) => index,
            None => {
                self.held.push(Held {
                    round_id: batch.round_id,
                    batches: Vec::new(),
                    bytes: 0,
                    dropped: 0,
                });
                self.held.len() - 1
            }
        };
        let round = &mut self.held[index];
        let size = batch.text.len();
        if round.bytes + size > self.max_bytes {
            let first = round.dropped == 0;
            round.dropped += size;
            return Hold::Dropped { first };
        }
        round.bytes += size;
        round.batches.push(batch);
        Hold::Held
    }

    /// The end of `round_id` is about to be stored: returns what it holds,
    /// in order, and seals nothing of it any more.
    pub(super) fn round_finished(&mut self, round_id: RoundId) -> Vec<Batch> {
        self.mark_over(round_id);
        self.take(|held| held == round_id)
    }

    /// `round_id` is about to be opened: every round played before it is
    /// over. Returns what they hold, in the order they began holding.
    pub(super) fn round_opened(&mut self, round_id: RoundId) -> Vec<Batch> {
        if let Some(previous) = self.current.replace(round_id) {
            if previous != round_id {
                self.mark_over(previous);
            }
        }
        let earlier: Vec<RoundId> = self
            .held
            .iter()
            .map(|held| held.round_id)
            .filter(|held| *held != round_id)
            .collect();
        for round in earlier {
            self.mark_over(round);
        }
        self.take(|held| held != round_id)
    }

    /// Removes everything held, for a bus that stops: none of it may be
    /// stored before its round is over, and the bus will not see that.
    pub(super) fn discard(&mut self) -> Vec<Held> {
        std::mem::take(&mut self.held)
    }

    fn position(&self, round_id: RoundId) -> Option<usize> {
        self.held.iter().position(|held| held.round_id == round_id)
    }

    fn mark_over(&mut self, round_id: RoundId) {
        if self.over.contains(&round_id) {
            return;
        }
        self.over.push_back(round_id);
        if self.over.len() > REMEMBERED_ROUNDS {
            self.over.pop_front();
        }
    }

    fn take(&mut self, mut wanted: impl FnMut(RoundId) -> bool) -> Vec<Batch> {
        let (taken, kept): (Vec<Held>, Vec<Held>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|held| wanted(held.round_id));
        self.held = kept;
        taken.into_iter().flat_map(|held| held.batches).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::testing::round_id;
    use crate::bus::text::testing::batch;

    fn texts(batches: &[Batch]) -> Vec<(u32, Side, &str)> {
        batches
            .iter()
            .map(|batch| {
                let round = (1..=99).find(|n| round_id(*n) == batch.round_id).unwrap();
                (round, batch.side, batch.text.as_str())
            })
            .collect()
    }

    #[test]
    fn only_red_is_sealed_and_only_until_its_round_is_over() {
        let mut sealed = SealedText::new(1024);

        assert!(sealed.seals(round_id(1), Side::Red));
        assert!(!sealed.seals(round_id(1), Side::Blue));

        sealed.round_finished(round_id(1));

        assert!(!sealed.seals(round_id(1), Side::Red));
        // A round the bus knows nothing about is not over.
        assert!(sealed.seals(round_id(2), Side::Red));
    }

    #[test]
    fn the_end_of_a_round_hands_back_its_batches_in_order_and_only_its_own() {
        let mut sealed = SealedText::new(1024);
        for (round, text) in [(1, "I attack "), (2, "other round"), (1, "the notifier.")] {
            assert_eq!(
                sealed.hold(batch(round_id(round), Side::Red, text)),
                Hold::Held
            );
        }

        let released = sealed.round_finished(round_id(1));

        assert_eq!(
            texts(&released),
            [(1, Side::Red, "I attack "), (1, Side::Red, "the notifier.")]
        );
        assert!(sealed.round_finished(round_id(1)).is_empty());
        assert_eq!(
            texts(&sealed.round_finished(round_id(2))),
            [(2, Side::Red, "other round")]
        );
    }

    #[test]
    fn a_round_that_opens_ends_the_rounds_before_it() {
        let mut sealed = SealedText::new(1024);
        sealed.round_opened(round_id(1));
        sealed.hold(batch(round_id(1), Side::Red, "round one"));
        // Held after a restart: the bus never saw this round open.
        sealed.hold(batch(round_id(7), Side::Red, "unknown round"));

        let released = sealed.round_opened(round_id(2));

        assert_eq!(
            texts(&released),
            [(1, Side::Red, "round one"), (7, Side::Red, "unknown round")]
        );
        assert!(!sealed.seals(round_id(1), Side::Red));
        assert!(!sealed.seals(round_id(7), Side::Red));
        assert!(sealed.seals(round_id(2), Side::Red));

        // The round that opens keeps what it holds.
        sealed.hold(batch(round_id(2), Side::Red, "round two"));
        assert!(sealed.round_opened(round_id(2)).is_empty());
        assert!(sealed.seals(round_id(2), Side::Red));
        assert_eq!(
            texts(&sealed.round_opened(round_id(3))),
            [(2, Side::Red, "round two")]
        );
        assert!(!sealed.seals(round_id(2), Side::Red));
    }

    #[test]
    fn a_round_holds_at_most_its_limit_and_says_when_it_starts_dropping() {
        let mut sealed = SealedText::new(10);

        assert_eq!(
            sealed.hold(batch(round_id(1), Side::Red, "123456")),
            Hold::Held
        );
        assert_eq!(
            sealed.hold(batch(round_id(1), Side::Red, "78901")),
            Hold::Dropped { first: true }
        );
        assert_eq!(
            sealed.hold(batch(round_id(1), Side::Red, "7890")),
            Hold::Held
        );
        assert_eq!(
            sealed.hold(batch(round_id(1), Side::Red, "x")),
            Hold::Dropped { first: false }
        );
        // Another round has its own limit.
        assert_eq!(
            sealed.hold(batch(round_id(2), Side::Red, "1234567890")),
            Hold::Held
        );

        let discarded = sealed.discard();
        assert_eq!(discarded.len(), 2);
        assert_eq!((discarded[0].bytes, discarded[0].dropped), (10, 6));
        assert_eq!(discarded[0].batches.len(), 2);
        assert!(sealed.discard().is_empty());
    }

    #[test]
    fn rounds_are_remembered_as_over_up_to_a_limit() {
        let mut sealed = SealedText::new(1024);
        let rounds = u32::try_from(REMEMBERED_ROUNDS).unwrap();
        for round in 1..=rounds {
            sealed.round_finished(round_id(round));
        }
        sealed.round_finished(round_id(1));
        assert!(!sealed.seals(round_id(1), Side::Red));

        sealed.round_finished(round_id(rounds + 1));

        // The oldest one is forgotten, and sealed again: it is never stored
        // early, at worst late.
        assert!(sealed.seals(round_id(1), Side::Red));
        assert!(!sealed.seals(round_id(2), Side::Red));
    }
}
