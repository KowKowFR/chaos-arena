//! The numbering of the chunks of text the agents send
//! (`POST /agents/rounds/{id}/text`): what makes a chunk sent twice harmless.
//!
//! Each side numbers its chunks of a round from 1 (`docs/agent-api.md`). The
//! referee keeps the highest number it accepted from each side in each round:
//! a chunk numbered above it is new and its text is appended, whatever the
//! distance (a chunk the agent gave up on leaves a gap); a chunk numbered at
//! or below it is a repeat or arrives too late, and is dropped.

use std::collections::VecDeque;

use common::{RoundId, Side};

/// Rounds whose numbering is kept. Text is only accepted for the round being
/// played, so two would do; the others are margin.
pub(super) const REMEMBERED_ROUNDS: usize = 8;

/// The highest `seq` accepted from each side in the most recent rounds.
#[derive(Debug, Default)]
pub(super) struct ChunkNumbers {
    /// One entry per round, the round that got its first chunk last at the
    /// end; Red's number first.
    rounds: VecDeque<(RoundId, [u64; 2])>,
}

impl ChunkNumbers {
    /// The highest `seq` accepted from `side` in `round_id`; `0` before its
    /// first chunk.
    pub(super) fn last(&self, round_id: RoundId, side: Side) -> u64 {
        self.rounds
            .iter()
            .find(|(round, _)| *round == round_id)
            .map_or(0, |(_, last)| last[index(side)])
    }

    /// Whether chunk `seq` of `side` in `round_id` is new: numbered above
    /// every chunk accepted so far.
    pub(super) fn is_new(&self, round_id: RoundId, side: Side, seq: u64) -> bool {
        seq > self.last(round_id, side)
    }

    /// Records that chunk `seq` of `side` in `round_id` was accepted. The
    /// numbering of the oldest round is forgotten past
    /// [`REMEMBERED_ROUNDS`].
    pub(super) fn accept(&mut self, round_id: RoundId, side: Side, seq: u64) {
        if let Some((_, last)) = self.rounds.iter_mut().find(|(round, _)| *round == round_id) {
            last[index(side)] = last[index(side)].max(seq);
            return;
        }
        let mut last = [0; 2];
        last[index(side)] = seq;
        self.rounds.push_back((round_id, last));
        if self.rounds.len() > REMEMBERED_ROUNDS {
            self.rounds.pop_front();
        }
    }
}

const fn index(side: Side) -> usize {
    match side {
        Side::Red => 0,
        Side::Blue => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::testing::round_id;

    #[test]
    fn a_side_starts_at_zero_and_keeps_its_highest_accepted_number() {
        let mut numbers = ChunkNumbers::default();
        assert_eq!(numbers.last(round_id(1), Side::Blue), 0);
        assert!(numbers.is_new(round_id(1), Side::Blue, 1));
        assert!(!numbers.is_new(round_id(1), Side::Blue, 0));

        numbers.accept(round_id(1), Side::Blue, 1);
        numbers.accept(round_id(1), Side::Blue, 2);

        assert_eq!(numbers.last(round_id(1), Side::Blue), 2);
        // A repeat and a late chunk are not new.
        assert!(!numbers.is_new(round_id(1), Side::Blue, 2));
        assert!(!numbers.is_new(round_id(1), Side::Blue, 1));
        // A gap is.
        assert!(numbers.is_new(round_id(1), Side::Blue, 9));
        numbers.accept(round_id(1), Side::Blue, 9);
        assert_eq!(numbers.last(round_id(1), Side::Blue), 9);
        // Accepting a lower number never moves it back.
        numbers.accept(round_id(1), Side::Blue, 4);
        assert_eq!(numbers.last(round_id(1), Side::Blue), 9);
    }

    #[test]
    fn each_side_of_each_round_has_its_own_numbering() {
        let mut numbers = ChunkNumbers::default();

        numbers.accept(round_id(1), Side::Red, 5);
        numbers.accept(round_id(2), Side::Blue, 3);

        assert_eq!(numbers.last(round_id(1), Side::Red), 5);
        assert_eq!(numbers.last(round_id(1), Side::Blue), 0);
        assert_eq!(numbers.last(round_id(2), Side::Red), 0);
        assert_eq!(numbers.last(round_id(2), Side::Blue), 3);
        assert!(numbers.is_new(round_id(2), Side::Red, 1));
    }

    #[test]
    fn the_oldest_round_is_forgotten_beyond_the_rounds_kept() {
        let mut numbers = ChunkNumbers::default();
        let rounds = u32::try_from(REMEMBERED_ROUNDS).unwrap();
        for round in 1..=rounds {
            numbers.accept(round_id(round), Side::Blue, u64::from(round));
        }
        // A round already kept does not push another one out.
        numbers.accept(round_id(1), Side::Red, 7);
        assert_eq!(numbers.last(round_id(1), Side::Blue), 1);

        numbers.accept(round_id(rounds + 1), Side::Blue, 1);

        assert_eq!(numbers.last(round_id(1), Side::Blue), 0);
        assert_eq!(numbers.last(round_id(1), Side::Red), 0);
        assert_eq!(numbers.last(round_id(2), Side::Blue), 2);
        assert_eq!(numbers.last(round_id(rounds + 1), Side::Blue), 1);
    }
}
