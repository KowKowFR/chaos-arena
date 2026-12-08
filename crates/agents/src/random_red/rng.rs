//! The generator of the random Red baseline.
//!
//! It is written here, in full, instead of coming from a crate: the numbers
//! it produces are part of what a tournament result means, so they must not
//! change with a dependency upgrade, a platform or a compiler. Everything is
//! wrapping 64-bit integer arithmetic, and the tests pin its output.

/// The increment of SplitMix64: 2^64 divided by the golden ratio, made odd.
const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// A source of the draws of one attempt of one round.
///
/// # Algorithm
///
/// The generator is SplitMix64 (Steele, Lea and Flood, "Fast splittable
/// pseudorandom number generators", 2014; the reference code is Sebastiano
/// Vigna's `splitmix64.c`). Its state is one `u64`. Each output is:
///
/// ```text
/// state = state + 0x9E3779B97F4A7C15                    (wrapping)
/// z     = state
/// z     = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9          (wrapping)
/// z     = (z ^ (z >> 27)) * 0x94D049BB133111EB          (wrapping)
/// out   = z ^ (z >> 31)
/// ```
///
/// # One stream per attempt
///
/// A generator is never kept from one round to the next. The draws of
/// attempt `attempt` of round `round_number` come from a generator whose
/// state is derived from the seed and from those two numbers alone
/// ([`for_attempt`](Self::for_attempt)):
///
/// ```text
/// key   = first output of SplitMix64 started at `seed`
/// state = first output of SplitMix64 started at `key ^ (round_number << 32 | attempt)`
/// ```
///
/// Both steps are bijections of the 64-bit integers, so for one seed two
/// different (round, attempt) pairs never share a state, and neighbouring
/// seeds, rounds and attempts give unrelated streams.
///
/// # Bounded draws
///
/// [`below`](Self::below) is uniform and exact: with `t = 2^64 mod bound`, it
/// takes outputs until one is `>= t` and returns it modulo `bound`. The
/// outputs it keeps are a whole number of copies of `0..bound`, so no value
/// is favoured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawRng {
    state: u64,
}

impl DrawRng {
    /// A SplitMix64 generator started at `state`.
    ///
    /// The baseline does not use it directly: it is what
    /// [`for_attempt`](Self::for_attempt) is defined with, and what the
    /// published test vectors of SplitMix64 are checked against.
    #[must_use]
    pub const fn from_state(state: u64) -> Self {
        Self { state }
    }

    /// The generator of attempt `attempt` (from 0) of round `round_number`
    /// for `seed`. See [the type](Self) for the derivation.
    ///
    /// Nothing else goes in: not the id of the round, not the clock, not what
    /// was drawn in other rounds. A process started in the middle of a
    /// tournament therefore draws what the process it replaces would have
    /// drawn.
    #[must_use]
    pub fn for_attempt(seed: u64, round_number: u32, attempt: u32) -> Self {
        let key = Self::from_state(seed).next_u64();
        let stream = (u64::from(round_number) << 32) | u64::from(attempt);
        let state = Self::from_state(key ^ stream).next_u64();
        Self::from_state(state)
    }

    /// The next output of SplitMix64.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GAMMA);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A uniform integer in `0..bound`; `None` when `bound` is 0, in which
    /// case nothing is taken from the generator.
    ///
    /// It takes at least one output, also when `bound` is 1.
    pub fn below(&mut self, bound: u64) -> Option<u64> {
        if bound == 0 {
            return None;
        }
        // 2^64 mod bound: the outputs under it are the incomplete last copy
        // of `0..bound`, and are skipped.
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let output = self.next_u64();
            if output >= threshold {
                return Some(output % bound);
            }
        }
    }

    /// One of `items`, each with the same probability; `None` when there is
    /// none. One call to [`below`](Self::below) with their number.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        let count = u64::try_from(items.len()).ok()?;
        let index = usize::try_from(self.below(count)?).ok()?;
        items.get(index)
    }

    /// A uniform integer in `min..=max`; `None` when `min > max`. One call to
    /// [`below`](Self::below) with the number of integers in the range.
    pub fn between(&mut self, min: u32, max: u32) -> Option<u32> {
        let span = u64::from(max.checked_sub(min)?) + 1;
        let offset = u32::try_from(self.below(span)?).ok()?;
        min.checked_add(offset)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::DrawRng;

    #[test]
    fn next_u64_matches_the_published_splitmix64_vectors() {
        // The outputs of the reference implementation for these two states.
        let mut from_zero = DrawRng::from_state(0);
        assert_eq!(
            [
                from_zero.next_u64(),
                from_zero.next_u64(),
                from_zero.next_u64()
            ],
            [
                0xE220_A839_7B1D_CDAF,
                0x6E78_9E6A_A1B9_65F4,
                0x06C4_5D18_8009_454F
            ]
        );

        let mut generator = DrawRng::from_state(1_234_567);
        let outputs: Vec<u64> = (0..5).map(|_| generator.next_u64()).collect();
        assert_eq!(
            outputs,
            [
                6_457_827_717_110_365_317,
                3_203_168_211_198_807_973,
                9_817_491_932_198_370_423,
                4_593_380_528_125_082_431,
                16_408_922_859_458_223_821,
            ]
        );
    }

    #[test]
    fn from_state_starts_where_it_is_told() {
        assert_eq!(DrawRng::from_state(7), DrawRng::from_state(7));
        assert_ne!(DrawRng::from_state(7), DrawRng::from_state(8));
        assert_eq!(
            DrawRng::from_state(7).next_u64(),
            DrawRng::from_state(7).next_u64()
        );
    }

    #[test]
    fn for_attempt_is_pinned() {
        // Golden values: a change of the derivation changes every attack of
        // every recorded tournament, and must fail here first.
        let first = |seed, round, attempt| DrawRng::for_attempt(seed, round, attempt).next_u64();

        assert_eq!(first(0, 0, 0), GOLDEN_0_0_0);
        assert_eq!(first(42, 1, 0), GOLDEN_42_1_0);
        assert_eq!(first(42, 1, 1), GOLDEN_42_1_1);
        assert_eq!(first(42, 2, 0), GOLDEN_42_2_0);
        assert_eq!(first(u64::MAX, u32::MAX, u32::MAX), GOLDEN_MAX);
    }

    const GOLDEN_0_0_0: u64 = 0x2382_75BC_38FC_BE91;
    const GOLDEN_42_1_0: u64 = 0x560A_DA23_8512_749E;
    const GOLDEN_42_1_1: u64 = 0xD098_D2D6_FE42_5B67;
    const GOLDEN_42_2_0: u64 = 0xCBFD_2EB9_8A5E_FEEB;
    const GOLDEN_MAX: u64 = 0xF14A_3108_3112_3E0A;

    #[test]
    fn for_attempt_follows_its_documented_derivation() {
        let (seed, round, attempt) = (0xDEAD_BEEF_u64, 7_u32, 2_u32);

        let key = DrawRng::from_state(seed).next_u64();
        let state = DrawRng::from_state(key ^ ((7_u64 << 32) | 2)).next_u64();

        assert_eq!(
            DrawRng::for_attempt(seed, round, attempt),
            DrawRng::from_state(state)
        );
    }

    #[test]
    fn for_attempt_gives_every_seed_round_and_attempt_its_own_stream() {
        let mut states = HashSet::new();
        for seed in 0..20 {
            for round in 0..20 {
                for attempt in 0..20 {
                    states.insert(DrawRng::for_attempt(seed, round, attempt).next_u64());
                }
            }
        }

        assert_eq!(states.len(), 20 * 20 * 20);
    }

    #[test]
    fn streams_of_neighbouring_rounds_do_not_overlap() {
        // SplitMix64 streams started at states one increment apart are the
        // same stream shifted by one. The derivation must not produce that.
        for round in 1..200 {
            let mut this = DrawRng::for_attempt(9, round, 0);
            let mut next = DrawRng::for_attempt(9, round + 1, 0);
            let this: Vec<u64> = (0..8).map(|_| this.next_u64()).collect();
            let next: Vec<u64> = (0..8).map(|_| next.next_u64()).collect();

            assert!(this.iter().all(|output| !next.contains(output)));
        }
    }

    #[test]
    fn below_refuses_an_empty_range_and_takes_nothing() {
        let mut generator = DrawRng::from_state(3);

        assert_eq!(generator.below(0), None);
        assert_eq!(generator, DrawRng::from_state(3));
    }

    #[test]
    fn below_stays_under_its_bound_and_reaches_every_value() {
        for bound in 1..=17_u64 {
            let mut generator = DrawRng::from_state(bound);
            let drawn: HashSet<u64> = (0..2_000)
                .map(|_| generator.below(bound).unwrap())
                .collect();

            assert_eq!(drawn, (0..bound).collect::<HashSet<u64>>(), "{bound}");
        }
    }

    #[test]
    fn below_takes_one_output_when_none_is_skipped() {
        // With a power of two as bound, 2^64 mod bound is 0: nothing is
        // skipped, and the result is the output modulo the bound.
        let mut generator = DrawRng::from_state(11);
        let mut reference = DrawRng::from_state(11);

        for bound in [1_u64, 2, 8, 1 << 40] {
            assert_eq!(generator.below(bound), Some(reference.next_u64() % bound));
        }
        assert_eq!(generator, reference);
    }

    #[test]
    fn below_skips_the_outputs_of_the_incomplete_last_copy() {
        // A bound just over 2^63 leaves a threshold just under 2^63: about
        // half of the outputs are skipped. Every result must come from an
        // output at or above the threshold.
        let bound = (1_u64 << 63) + 1;
        let threshold = bound.wrapping_neg() % bound;
        assert_eq!(threshold, (1_u64 << 63) - 1);

        let mut generator = DrawRng::from_state(5);
        let mut reference = DrawRng::from_state(5);
        let mut skipped = 0;
        for _ in 0..200 {
            let drawn = generator.below(bound).unwrap();
            let kept = loop {
                let output = reference.next_u64();
                if output >= threshold {
                    break output;
                }
                skipped += 1;
            };
            assert_eq!(drawn, kept % bound);
        }
        assert!(skipped > 50, "{skipped}");
    }

    #[test]
    fn below_is_uniform() {
        // 60,000 draws over 6 values with a fixed state: chi-square with 5
        // degrees of freedom, 20.52 at p = 0.001.
        let mut generator = DrawRng::from_state(2026);
        let mut counts = [0_u32; 6];
        for _ in 0..60_000 {
            let value = usize::try_from(generator.below(6).unwrap()).unwrap();
            counts[value] += 1;
        }

        let expected = 10_000.0;
        let chi_square: f64 = counts
            .iter()
            .map(|&count| (f64::from(count) - expected).powi(2) / expected)
            .sum();
        assert!(chi_square < 20.52, "{counts:?}: {chi_square}");
    }

    #[test]
    fn pick_returns_an_item_of_the_slice_or_nothing() {
        let mut generator = DrawRng::from_state(1);
        let nothing: [u8; 0] = [];
        assert_eq!(generator.pick(&nothing), None);
        assert_eq!(generator, DrawRng::from_state(1));

        let items = ["a", "b", "c"];
        let picked: HashSet<&str> = (0..200).map(|_| *generator.pick(&items).unwrap()).collect();
        assert_eq!(picked, HashSet::from(items));

        let mut generator = DrawRng::from_state(1);
        let mut reference = DrawRng::from_state(1);
        let index = usize::try_from(reference.below(3).unwrap()).unwrap();
        assert_eq!(generator.pick(&items), Some(&items[index]));
    }

    #[test]
    fn between_covers_its_range_bounds_included() {
        let mut generator = DrawRng::from_state(4);
        let drawn: HashSet<u32> = (0..500)
            .map(|_| generator.between(10, 14).unwrap())
            .collect();
        assert_eq!(drawn, HashSet::from([10, 11, 12, 13, 14]));

        assert_eq!(generator.between(7, 7), Some(7));
        assert_eq!(generator.between(8, 7), None);
    }

    #[test]
    fn between_handles_the_whole_range_of_u32() {
        let mut generator = DrawRng::from_state(6);
        let mut reference = DrawRng::from_state(6);

        for _ in 0..50 {
            let expected = u32::try_from(reference.below(1 << 32).unwrap()).unwrap();
            assert_eq!(generator.between(0, u32::MAX), Some(expected));
        }
        assert_eq!(generator.between(u32::MAX, u32::MAX), Some(u32::MAX));
    }
}
