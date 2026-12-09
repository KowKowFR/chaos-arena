//! The choice of the random Red baseline: what may be drawn in a round, and
//! the draw.

use std::ops::RangeInclusive;

use common::agent_api::{AttackRefusalReason, RedBriefing};
use common::{Attack, FaultKind, Service};

use super::rng::DrawRng;

/// The justification of every attack of the baseline.
///
/// It is shown to the spectators next to the attack. It says what the player
/// is, and nothing else: no seed, no round, nothing about the draw that the
/// attack itself does not show.
pub const JUSTIFICATION: &str = "Random baseline: this fault was picked at random among those \
     the catalogue allows in this round, with no strategy behind it.";

/// One fault kind Red may draw, with what may be asked of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct KindOptions {
    kind: FaultKind,
    /// Sorted by wire name, without duplicates, never empty.
    targets: Vec<Service>,
    /// The bounds of the intensity; `None` for a kind that takes none.
    intensity: Option<RangeInclusive<u32>>,
}

/// The faults Red may draw from in one round, in a canonical order.
///
/// Built from the catalogue of a [`RedBriefing`], then narrowed by the
/// refusals of the referee ([`refuse`](Self::refuse)).
///
/// # What is allowed
///
/// A kind may be drawn when its catalogue entry is `available`, names at
/// least one target, and has either no intensity bounds or bounds with
/// `min <= max`. The `available` flag is the only source for the rule "same
/// kind not twice in a row": it is the referee that applies that rule, and
/// the history of the briefing is not read a second time here. The state of
/// the cluster and the history do not influence the draw at all.
///
/// A catalogue holds one entry per kind. If it holds several for one kind,
/// the first one counts, as in [`RedBriefing::entry`], which is what the
/// referee looks an attack up with.
///
/// # Canonical order
///
/// Kinds are sorted by their wire name (`"bad_config"` first), and the
/// targets of each kind by theirs. The order in which the referee lists the
/// entries or the targets therefore changes nothing, and neither would a
/// reordering of the Rust enums: the wire names are the contract.
///
/// # The draw
///
/// [`draw`](Self::draw) is three uniform draws, in this order:
///
/// 1. a kind, among the kinds that may be drawn;
/// 2. a target, among the targets of that kind;
/// 3. an intensity, among the integers of that kind's bounds, both included.
///    A kind without bounds gets no intensity and takes no draw.
///
/// So every allowed kind has the same probability, whatever its number of
/// targets and the width of its bounds. Results are aggregated per fault
/// kind: this gives every kind the same expected number of rounds, where a
/// uniform draw over all combinations would give almost every round to the
/// kinds with the widest intensity range.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AllowedFaults {
    /// Sorted by wire name, one element per kind.
    kinds: Vec<KindOptions>,
}

impl AllowedFaults {
    /// What the catalogue of `briefing` allows in its round.
    #[must_use]
    pub fn from_briefing(briefing: &RedBriefing) -> Self {
        let mut seen: Vec<FaultKind> = Vec::new();
        let mut kinds: Vec<KindOptions> = Vec::new();

        for entry in &briefing.catalogue {
            if seen.contains(&entry.kind) {
                continue;
            }
            seen.push(entry.kind);

            let mut targets = entry.targets.clone();
            targets.sort_by_key(|target| target.as_str());
            targets.dedup();
            let intensity = entry
                .intensity
                .as_ref()
                .map(|bounds| bounds.min..=bounds.max);

            let drawable = entry.available
                && !targets.is_empty()
                && intensity.as_ref().is_none_or(|range| !range.is_empty());
            if drawable {
                kinds.push(KindOptions {
                    kind: entry.kind,
                    targets,
                    intensity,
                });
            }
        }

        kinds.sort_by_key(|options| options.kind.as_str());
        Self { kinds }
    }

    /// Whether nothing may be drawn.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// The kinds that may be drawn, in canonical order.
    pub fn kinds(&self) -> impl Iterator<Item = FaultKind> + '_ {
        self.kinds.iter().map(|options| options.kind)
    }

    /// Whether `attack` is one of the faults that may be drawn: its kind is
    /// allowed, its target is one of that kind's, and its intensity is within
    /// the bounds, or absent for a kind that takes none.
    #[must_use]
    pub fn allows(&self, attack: &Attack) -> bool {
        self.kinds
            .iter()
            .find(|options| options.kind == attack.kind)
            .is_some_and(|options| {
                options.targets.contains(&attack.target)
                    && match (&options.intensity, attack.intensity) {
                        (None, None) => true,
                        (Some(range), Some(intensity)) => range.contains(&intensity),
                        (None, Some(_)) | (Some(_), None) => false,
                    }
            })
    }

    /// Draws one attack; `None` when nothing may be drawn. See
    /// [the type](Self) for the distribution.
    ///
    /// The attack is a function of `self` and of the state of `rng`, and of
    /// nothing else. Its justification is [`JUSTIFICATION`].
    pub fn draw(&self, rng: &mut DrawRng) -> Option<Attack> {
        let options = rng.pick(&self.kinds)?;
        let target = *rng.pick(&options.targets)?;
        let intensity = match &options.intensity {
            None => None,
            Some(range) => Some(rng.between(*range.start(), *range.end())?),
        };

        Some(Attack {
            kind: options.kind,
            target,
            intensity,
            justification: JUSTIFICATION.to_owned(),
            second: None,
        })
    }

    /// Takes out what the referee refused, so that it is not drawn again in
    /// the round.
    ///
    /// The referee is the authority: a refusal of an attack the briefing
    /// allowed means the briefing does not describe what the referee
    /// enforces, and the part it contradicts is dropped.
    ///
    /// | Reason | What is taken out |
    /// | --- | --- |
    /// | `kind_unavailable` | The kind |
    /// | `target_not_allowed` | The target, for that kind; the kind with its last target |
    /// | `invalid_intensity`, `out_of_bounds` | The kind: its intensity rule is not the one of the briefing |
    /// | `pair_not_allowed` | The kind: the baseline attacks with one fault, so the referee contradicts the briefing |
    ///
    /// Every refusal removes at least the refused attack, so a round cannot
    /// submit the same refused attack twice. A refused combined attack (only
    /// Red's model submits one) takes nothing out: the referee may have
    /// refused either fault or the pair, and its message, which the model
    /// reads, says which.
    pub fn refuse(&mut self, attack: &Attack, reason: AttackRefusalReason) {
        if attack.is_combined() {
            return;
        }
        let kind = attack.kind;
        match reason {
            AttackRefusalReason::TargetNotAllowed => {
                for options in &mut self.kinds {
                    if options.kind == kind {
                        options.targets.retain(|target| *target != attack.target);
                    }
                }
                self.kinds.retain(|options| !options.targets.is_empty());
            }
            AttackRefusalReason::KindUnavailable
            | AttackRefusalReason::InvalidIntensity
            | AttackRefusalReason::OutOfBounds
            | AttackRefusalReason::PairNotAllowed => {
                self.kinds.retain(|options| options.kind != kind);
            }
        }
    }
}

/// The attack the baseline submits first in round `round_number` for `seed`,
/// given the briefing of that round; `None` when the catalogue allows
/// nothing.
///
/// This is the whole baseline as a pure function: the canonical form of the
/// catalogue ([`AllowedFaults::from_briefing`]), the generator of attempt 0
/// of the round ([`DrawRng::for_attempt`]) and one draw
/// ([`AllowedFaults::draw`]). With the seed and the briefings of a
/// tournament, it gives back the attacks of that tournament, on any machine.
#[must_use]
pub fn attack_for_round(seed: u64, round_number: u32, briefing: &RedBriefing) -> Option<Attack> {
    AllowedFaults::from_briefing(briefing).draw(&mut DrawRng::for_attempt(seed, round_number, 0))
}

#[cfg(test)]
pub(super) mod testing {
    //! Catalogues shared by the tests of the baseline.

    use common::agent_api::{CatalogueEntry, IntensityBounds, RedBriefing};
    use common::{FaultKind, Service};

    pub fn entry(
        kind: FaultKind,
        targets: &[Service],
        intensity: Option<(&str, u32, u32)>,
    ) -> CatalogueEntry {
        CatalogueEntry {
            kind,
            targets: targets.to_vec(),
            intensity: intensity.map(|(unit, min, max)| IntensityBounds {
                unit: unit.to_owned(),
                min,
                max,
            }),
            available: true,
            combinable: false,
        }
    }

    pub fn briefing(catalogue: Vec<CatalogueEntry>) -> RedBriefing {
        RedBriefing {
            catalogue,
            cluster_state: "gateway 2/2 ready, tasks 2/2 ready, notifier 1/1 ready".to_owned(),
            history: Vec::new(),
            pair_rules: Vec::new(),
        }
    }

    /// The eight kinds, with different numbers of targets and bounds of very
    /// different widths. The values are placeholders, not those of the game.
    pub fn full_catalogue() -> Vec<CatalogueEntry> {
        use FaultKind::{
            BadConfig, CpuStress, HttpError, MemoryStress, NetworkLatency, PacketLoss, PodKill,
            ScaleToZero,
        };
        use Service::{Gateway, Notifier, Tasks};

        vec![
            entry(PodKill, &Service::ALL, None),
            entry(NetworkLatency, &Service::ALL, Some(("ms", 100, 2000))),
            entry(PacketLoss, &Service::ALL, Some(("percent", 5, 50))),
            entry(HttpError, &[Gateway, Tasks], Some(("percent", 10, 100))),
            entry(CpuStress, &Service::ALL, Some(("percent", 50, 100))),
            entry(MemoryStress, &Service::ALL, Some(("MiB", 64, 512))),
            entry(BadConfig, &[Tasks, Notifier], None),
            entry(ScaleToZero, &[Tasks, Notifier], None),
        ]
    }

    /// The attacks of seed `0xC0FFEE00` over twelve rounds of the full
    /// catalogue, the kind of the previous round being not available.
    pub const GOLDEN_GAME: [&str; 12] = [
        "scale_to_zero notifier",
        "cpu_stress tasks 90",
        "scale_to_zero tasks",
        "cpu_stress notifier 72",
        "pod_kill tasks",
        "memory_stress notifier 107",
        "bad_config notifier",
        "http_error tasks 26",
        "packet_loss gateway 11",
        "cpu_stress notifier 72",
        "scale_to_zero notifier",
        "packet_loss tasks 20",
    ];

    /// The full catalogue with `kind` flagged as not available.
    pub fn full_briefing_without(kind: Option<FaultKind>) -> RedBriefing {
        let mut catalogue = full_catalogue();
        for entry in &mut catalogue {
            entry.available = Some(entry.kind) != kind;
        }
        briefing(catalogue)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashSet};

    use common::agent_api::{AttackRefusalReason, AttackVerdict, CatalogueEntry, RedBriefing};
    use common::{Attack, FaultKind, Service};

    use super::testing::{briefing, entry, full_briefing_without, full_catalogue, GOLDEN_GAME};
    use super::{attack_for_round, AllowedFaults, JUSTIFICATION};
    use crate::random_red::rng::DrawRng;

    type Combination = (FaultKind, Service, Option<u32>);

    fn combination(attack: &Attack) -> Combination {
        (attack.kind, attack.target, attack.intensity)
    }

    /// The four checks of `POST /agents/rounds/{id}/attack`, in the order of
    /// `docs/agent-api.md`, written from the contract and not from
    /// [`AllowedFaults`].
    fn referee_verdict(briefing: &RedBriefing, attack: &Attack) -> Result<(), AttackRefusalReason> {
        let Some(entry) = briefing.entry(attack.kind).filter(|entry| entry.available) else {
            return Err(AttackRefusalReason::KindUnavailable);
        };
        if !entry.targets.contains(&attack.target) {
            return Err(AttackRefusalReason::TargetNotAllowed);
        }
        match (&entry.intensity, attack.intensity) {
            (None, None) => Ok(()),
            (None, Some(_)) | (Some(_), None) => Err(AttackRefusalReason::InvalidIntensity),
            (Some(bounds), Some(intensity)) if bounds.contains(intensity) => Ok(()),
            (Some(_), Some(_)) => Err(AttackRefusalReason::OutOfBounds),
        }
    }

    /// Every attack the referee would accept for `briefing`.
    fn every_accepted_combination(briefing: &RedBriefing) -> BTreeSet<Combination> {
        let mut combinations = BTreeSet::new();
        for kind in FaultKind::ALL {
            for target in Service::ALL {
                let intensities = (0..=40).map(Some).chain([None]);
                for intensity in intensities {
                    let attack = Attack {
                        kind,
                        target,
                        intensity,
                        justification: String::new(),
                        second: None,
                    };
                    if referee_verdict(briefing, &attack).is_ok() {
                        combinations.insert(combination(&attack));
                    }
                }
            }
        }
        combinations
    }

    /// Draws for many seeds and rounds, and returns what came out.
    fn drawn_combinations(briefing: &RedBriefing) -> BTreeSet<Combination> {
        let mut drawn = BTreeSet::new();
        for seed in 0..40 {
            for round in 1..=60 {
                if let Some(attack) = attack_for_round(seed, round, briefing) {
                    assert_eq!(
                        referee_verdict(briefing, &attack),
                        Ok(()),
                        "{attack:?} for seed {seed}, round {round}"
                    );
                    assert_eq!(attack.justification, JUSTIFICATION);
                    drawn.insert(combination(&attack));
                }
            }
        }
        drawn
    }

    /// A small catalogue with every shape of entry: intensities of a few
    /// values so that every combination can be listed.
    fn small_catalogue() -> Vec<CatalogueEntry> {
        use FaultKind::{
            BadConfig, CpuStress, HttpError, NetworkLatency, PacketLoss, PodKill, ScaleToZero,
        };
        use Service::{Gateway, Notifier, Tasks};

        let mut unavailable = entry(PacketLoss, &Service::ALL, Some(("percent", 1, 3)));
        unavailable.available = false;

        vec![
            entry(NetworkLatency, &[Gateway, Tasks], Some(("ms", 1, 3))),
            entry(PodKill, &[Notifier], None),
            entry(CpuStress, &Service::ALL, Some(("percent", 40, 40))),
            unavailable,
            // Available, but nothing can be asked of them.
            entry(BadConfig, &[], None),
            entry(HttpError, &Service::ALL, Some(("percent", 9, 2))),
            entry(ScaleToZero, &[Tasks, Tasks], None),
        ]
    }

    #[test]
    fn only_what_the_referee_accepts_is_drawn_and_all_of_it_is_reachable() {
        let briefing = briefing(small_catalogue());

        let expected = every_accepted_combination(&briefing);
        // 2 targets x 3 intensities, 1, 3 targets x 1 intensity, 1.
        assert_eq!(expected.len(), 6 + 1 + 3 + 1);
        assert_eq!(drawn_combinations(&briefing), expected);
    }

    #[test]
    fn every_subset_of_a_catalogue_is_drawn_exactly() {
        // Every way of flagging four kinds as available or not: 16
        // catalogues, the empty one included.
        let kinds = small_catalogue();
        for mask in 0..16_u32 {
            let mut catalogue: Vec<CatalogueEntry> = kinds[..3].to_vec();
            catalogue.push(kinds[6].clone());
            for (index, entry) in catalogue.iter_mut().enumerate() {
                entry.available = mask & (1 << index) != 0;
            }
            let briefing = briefing(catalogue);

            assert_eq!(
                drawn_combinations(&briefing),
                every_accepted_combination(&briefing),
                "mask {mask:04b}"
            );
        }
    }

    #[test]
    fn nothing_is_drawn_from_a_catalogue_that_allows_nothing() {
        let empty = briefing(Vec::new());
        let mut all_unavailable = full_catalogue();
        for entry in &mut all_unavailable {
            entry.available = false;
        }
        let all_unavailable = briefing(all_unavailable);
        let unusable = briefing(vec![
            entry(FaultKind::BadConfig, &[], None),
            entry(FaultKind::HttpError, &Service::ALL, Some(("percent", 9, 2))),
        ]);

        for briefing in [empty, all_unavailable, unusable] {
            let allowed = AllowedFaults::from_briefing(&briefing);
            assert!(allowed.is_empty());
            assert_eq!(allowed.kinds().count(), 0);
            assert_eq!(allowed.draw(&mut DrawRng::for_attempt(1, 1, 0)), None);
            assert_eq!(attack_for_round(1, 1, &briefing), None);
        }
    }

    #[test]
    fn a_kind_that_is_not_available_is_never_drawn() {
        // The rule "same kind not twice in a row" reaches Red as the
        // `available` flag of the kind of the previous round.
        for previous in FaultKind::ALL {
            let briefing = full_briefing_without(Some(previous));
            let allowed = AllowedFaults::from_briefing(&briefing);

            assert_eq!(allowed.kinds().count(), 7);
            assert!(allowed.kinds().all(|kind| kind != previous));
            for round in 1..=400 {
                let attack = attack_for_round(3, round, &briefing).unwrap();
                assert_ne!(attack.kind, previous);
            }
        }
    }

    #[test]
    fn kinds_are_listed_in_the_order_of_their_wire_names() {
        let allowed = AllowedFaults::from_briefing(&full_briefing_without(None));

        let names: Vec<&str> = allowed.kinds().map(FaultKind::as_str).collect();
        assert_eq!(
            names,
            [
                "bad_config",
                "cpu_stress",
                "http_error",
                "memory_stress",
                "network_latency",
                "packet_loss",
                "pod_kill",
                "scale_to_zero",
            ]
        );
    }

    #[test]
    fn the_order_of_the_catalogue_and_of_the_targets_changes_nothing() {
        let original = full_briefing_without(Some(FaultKind::PodKill));

        let mut reversed = original.clone();
        reversed.catalogue.reverse();
        for entry in &mut reversed.catalogue {
            entry.targets.reverse();
        }
        let mut rotated = original.clone();
        rotated.catalogue.rotate_left(3);
        for entry in &mut rotated.catalogue {
            entry.targets.rotate_left(1);
            // Listing a target twice does not make it more likely.
            entry.targets.extend(entry.targets.clone());
        }

        assert_eq!(
            AllowedFaults::from_briefing(&original),
            AllowedFaults::from_briefing(&reversed)
        );
        assert_eq!(
            AllowedFaults::from_briefing(&original),
            AllowedFaults::from_briefing(&rotated)
        );
        for round in 1..=200 {
            let attack = attack_for_round(77, round, &original);
            assert_eq!(attack, attack_for_round(77, round, &reversed));
            assert_eq!(attack, attack_for_round(77, round, &rotated));
        }
    }

    #[test]
    fn the_cluster_state_and_the_history_do_not_influence_the_draw() {
        let plain = full_briefing_without(None);
        let mut other = plain.clone();
        other.cluster_state = "tasks 0/2 ready".to_owned();
        other.history.push(common::agent_api::PastAttack {
            round_number: 1,
            attack: attack_for_round(5, 1, &plain).unwrap(),
            diagnosis: None,
            winner: None,
        });

        for round in 1..=100 {
            assert_eq!(
                attack_for_round(5, round, &plain),
                attack_for_round(5, round, &other)
            );
        }
    }

    #[test]
    fn the_first_entry_of_a_kind_is_the_one_that_counts() {
        // What `RedBriefing::entry`, and so the referee, looks up.
        let mut unavailable = entry(FaultKind::PodKill, &Service::ALL, None);
        unavailable.available = false;
        let shadowed = briefing(vec![
            unavailable,
            entry(FaultKind::PodKill, &Service::ALL, None),
        ]);
        let first_wins = briefing(vec![
            entry(FaultKind::PodKill, &[Service::Tasks], None),
            entry(FaultKind::PodKill, &Service::ALL, None),
        ]);

        assert!(AllowedFaults::from_briefing(&shadowed).is_empty());
        assert_eq!(
            drawn_combinations(&first_wins),
            BTreeSet::from([(FaultKind::PodKill, Service::Tasks, None)])
        );
    }

    #[test]
    fn allows_says_what_may_be_drawn() {
        let allowed = AllowedFaults::from_briefing(&briefing(small_catalogue()));
        let attack = |kind, target, intensity| Attack {
            kind,
            target,
            intensity,
            justification: String::new(),
            second: None,
        };
        let latency = FaultKind::NetworkLatency;

        assert!(allowed.allows(&attack(latency, Service::Gateway, Some(1))));
        assert!(allowed.allows(&attack(latency, Service::Tasks, Some(3))));
        assert!(allowed.allows(&attack(FaultKind::PodKill, Service::Notifier, None)));

        // Target, bounds, missing and unexpected intensity, kind.
        assert!(!allowed.allows(&attack(latency, Service::Notifier, Some(1))));
        assert!(!allowed.allows(&attack(latency, Service::Gateway, Some(4))));
        assert!(!allowed.allows(&attack(latency, Service::Gateway, Some(0))));
        assert!(!allowed.allows(&attack(latency, Service::Gateway, None)));
        assert!(!allowed.allows(&attack(FaultKind::PodKill, Service::Notifier, Some(1))));
        assert!(!allowed.allows(&attack(FaultKind::PacketLoss, Service::Tasks, Some(2))));
        assert!(!allowed.allows(&attack(FaultKind::MemoryStress, Service::Tasks, Some(2))));
    }

    #[test]
    fn allows_agrees_with_the_referee_on_every_combination() {
        let briefing = briefing(small_catalogue());
        let allowed = AllowedFaults::from_briefing(&briefing);

        for kind in FaultKind::ALL {
            for target in Service::ALL {
                for intensity in (0..=45).map(Some).chain([None]) {
                    let attack = Attack {
                        kind,
                        target,
                        intensity,
                        justification: String::new(),
                        second: None,
                    };
                    assert_eq!(
                        allowed.allows(&attack),
                        referee_verdict(&briefing, &attack).is_ok(),
                        "{attack:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn draw_takes_a_kind_then_a_target_then_an_intensity() {
        let allowed = AllowedFaults::from_briefing(&briefing(vec![
            entry(FaultKind::PodKill, &Service::ALL, None),
            entry(
                FaultKind::NetworkLatency,
                &Service::ALL,
                Some(("ms", 100, 2000)),
            ),
        ]));
        // Canonical order: network_latency, pod_kill; gateway, notifier,
        // tasks.
        let kinds = [FaultKind::NetworkLatency, FaultKind::PodKill];
        let targets = [Service::Gateway, Service::Notifier, Service::Tasks];

        for state in 0..200 {
            let mut generator = DrawRng::from_state(state);
            let mut reference = DrawRng::from_state(state);

            let attack = allowed.draw(&mut generator).unwrap();

            let kind = kinds[usize::try_from(reference.below(2).unwrap()).unwrap()];
            let target = targets[usize::try_from(reference.below(3).unwrap()).unwrap()];
            let intensity = (kind == FaultKind::NetworkLatency)
                .then(|| 100 + u32::try_from(reference.below(1901).unwrap()).unwrap());
            assert_eq!(combination(&attack), (kind, target, intensity));
            // A kind without intensity takes no third draw.
            assert_eq!(generator, reference);
        }
    }

    #[test]
    fn the_justification_says_what_the_player_is_and_nothing_about_the_draw() {
        let briefing = full_briefing_without(None);
        let justifications: HashSet<String> = (1..=50)
            .map(|round| attack_for_round(8, round, &briefing).unwrap().justification)
            .collect();

        assert_eq!(justifications, HashSet::from([JUSTIFICATION.to_owned()]));
        assert!(JUSTIFICATION.starts_with("Random baseline"));
        assert_eq!(JUSTIFICATION.matches('.').count(), 1);
        assert!(!JUSTIFICATION.contains("  "));
        assert!(!JUSTIFICATION.chars().any(|c| c.is_ascii_digit()));
    }

    // The distribution. Each test draws with a fixed seed, so its statistic
    // is a constant: the thresholds are the chi-square values at p = 0.001.

    fn chi_square(counts: &[u32], expected: f64) -> f64 {
        counts
            .iter()
            .map(|&count| (f64::from(count) - expected).powi(2) / expected)
            .sum()
    }

    const ROUNDS: u32 = 48_000;

    #[test]
    fn every_kind_is_as_likely_whatever_its_targets_and_bounds() {
        let briefing = full_briefing_without(None);
        let mut counts: BTreeMap<FaultKind, u32> = BTreeMap::new();
        for round in 1..=ROUNDS {
            let attack = attack_for_round(2026, round, &briefing).unwrap();
            *counts.entry(attack.kind).or_default() += 1;
        }

        let counts: Vec<u32> = counts.into_values().collect();
        assert_eq!(counts.len(), 8);
        // 7 degrees of freedom.
        let statistic = chi_square(&counts, f64::from(ROUNDS) / 8.0);
        assert!(statistic < 24.32, "{counts:?}: {statistic}");
    }

    #[test]
    fn every_kind_is_as_likely_across_seeds_and_across_attempts() {
        let allowed = AllowedFaults::from_briefing(&full_briefing_without(None));
        let kinds: Vec<FaultKind> = allowed.kinds().collect();
        let index = |attack: &Attack| kinds.iter().position(|kind| *kind == attack.kind).unwrap();

        let mut by_seed = [0_u32; 8];
        let mut by_attempt = [0_u32; 8];
        for number in 0..ROUNDS {
            let seeded = allowed.draw(&mut DrawRng::for_attempt(u64::from(number), 1, 0));
            by_seed[index(&seeded.unwrap())] += 1;
            let retried = allowed.draw(&mut DrawRng::for_attempt(2026, 1, number));
            by_attempt[index(&retried.unwrap())] += 1;
        }

        for counts in [by_seed, by_attempt] {
            let statistic = chi_square(&counts, f64::from(ROUNDS) / 8.0);
            assert!(statistic < 24.32, "{counts:?}: {statistic}");
        }
    }

    #[test]
    fn the_targets_of_a_kind_are_as_likely_as_each_other() {
        let briefing = full_briefing_without(None);
        let mut counts: BTreeMap<FaultKind, BTreeMap<Service, u32>> = BTreeMap::new();
        for round in 1..=ROUNDS {
            let attack = attack_for_round(2026, round, &briefing).unwrap();
            *counts
                .entry(attack.kind)
                .or_default()
                .entry(attack.target)
                .or_default() += 1;
        }

        for (kind, targets) in counts {
            let counts: Vec<u32> = targets.into_values().collect();
            let total: u32 = counts.iter().sum();
            let expected = f64::from(total) / f64::from(u32::try_from(counts.len()).unwrap());
            let statistic = chi_square(&counts, expected);
            // 2 degrees of freedom for three targets, 1 for two.
            let threshold = if counts.len() == 3 { 13.82 } else { 10.83 };
            assert!(statistic < threshold, "{kind}: {counts:?}: {statistic}");
        }
    }

    #[test]
    fn the_intensity_is_uniform_over_its_bounds() {
        // One kind, one target, ten intensities: 9 degrees of freedom.
        let narrow = briefing(vec![entry(
            FaultKind::PacketLoss,
            &[Service::Tasks],
            Some(("percent", 21, 30)),
        )]);
        let mut counts = [0_u32; 10];
        for round in 1..=ROUNDS {
            let intensity = attack_for_round(2026, round, &narrow)
                .unwrap()
                .intensity
                .unwrap();
            counts[usize::try_from(intensity - 21).unwrap()] += 1;
        }
        let statistic = chi_square(&counts, f64::from(ROUNDS) / 10.0);
        assert!(statistic < 27.88, "{counts:?}: {statistic}");

        // A wide range, in ten buckets of 190 values, and both bounds are
        // reached.
        let wide = briefing(vec![entry(
            FaultKind::NetworkLatency,
            &[Service::Tasks],
            Some(("ms", 100, 1999)),
        )]);
        let mut buckets = [0_u32; 10];
        let (mut lowest, mut highest) = (u32::MAX, 0);
        for round in 1..=ROUNDS {
            let intensity = attack_for_round(2026, round, &wide)
                .unwrap()
                .intensity
                .unwrap();
            buckets[usize::try_from((intensity - 100) / 190).unwrap()] += 1;
            lowest = lowest.min(intensity);
            highest = highest.max(intensity);
        }
        let statistic = chi_square(&buckets, f64::from(ROUNDS) / 10.0);
        assert!(statistic < 27.88, "{buckets:?}: {statistic}");
        assert_eq!((lowest, highest), (100, 1999));
    }

    #[test]
    fn the_kind_of_a_round_says_nothing_about_the_kind_of_the_next() {
        // Pairs of consecutive rounds over three kinds: nine cells, each
        // expected as often as the others (8 degrees of freedom).
        let briefing = briefing(vec![
            entry(FaultKind::PodKill, &Service::ALL, None),
            entry(FaultKind::BadConfig, &Service::ALL, None),
            entry(FaultKind::ScaleToZero, &Service::ALL, None),
        ]);
        let kinds: Vec<FaultKind> = AllowedFaults::from_briefing(&briefing).kinds().collect();
        let kind_of = |round| {
            let attack = attack_for_round(2026, round, &briefing).unwrap();
            kinds.iter().position(|kind| *kind == attack.kind).unwrap()
        };

        let mut cells = [0_u32; 9];
        for round in 1..=ROUNDS {
            cells[kind_of(round) * 3 + kind_of(round + 1)] += 1;
        }

        let statistic = chi_square(&cells, f64::from(ROUNDS) / 9.0);
        assert!(statistic < 26.12, "{cells:?}: {statistic}");
    }

    // Refusals.

    #[test]
    fn a_refused_kind_is_taken_out() {
        for reason in [
            AttackRefusalReason::KindUnavailable,
            AttackRefusalReason::InvalidIntensity,
            AttackRefusalReason::OutOfBounds,
        ] {
            let briefing = full_briefing_without(None);
            let mut allowed = AllowedFaults::from_briefing(&briefing);
            let refused = attack_for_round(1, 1, &briefing).unwrap();

            allowed.refuse(&refused, reason);

            assert_eq!(allowed.kinds().count(), 7);
            assert!(allowed.kinds().all(|kind| kind != refused.kind));
            for attempt in 0..300 {
                let next = allowed
                    .draw(&mut DrawRng::for_attempt(1, 1, attempt))
                    .unwrap();
                assert_ne!(next.kind, refused.kind);
                assert_eq!(referee_verdict(&briefing, &next), Ok(()));
            }
        }
    }

    #[test]
    fn a_refused_target_is_taken_out_for_its_kind_only() {
        let briefing = briefing(vec![
            entry(FaultKind::PodKill, &Service::ALL, None),
            entry(FaultKind::BadConfig, &[Service::Tasks], None),
        ]);
        let mut allowed = AllowedFaults::from_briefing(&briefing);
        let attack = |kind, target| Attack {
            kind,
            target,
            intensity: None,
            justification: JUSTIFICATION.to_owned(),
            second: None,
        };
        let reason = AttackRefusalReason::TargetNotAllowed;

        allowed.refuse(&attack(FaultKind::PodKill, Service::Tasks), reason);

        assert!(!allowed.allows(&attack(FaultKind::PodKill, Service::Tasks)));
        assert!(allowed.allows(&attack(FaultKind::PodKill, Service::Gateway)));
        assert!(allowed.allows(&attack(FaultKind::PodKill, Service::Notifier)));
        assert!(allowed.allows(&attack(FaultKind::BadConfig, Service::Tasks)));

        // A kind goes with its last target.
        allowed.refuse(&attack(FaultKind::BadConfig, Service::Tasks), reason);
        assert_eq!(allowed.kinds().collect::<Vec<_>>(), [FaultKind::PodKill]);
        allowed.refuse(&attack(FaultKind::PodKill, Service::Gateway), reason);
        allowed.refuse(&attack(FaultKind::PodKill, Service::Notifier), reason);
        assert!(allowed.is_empty());
        assert_eq!(allowed.draw(&mut DrawRng::for_attempt(1, 1, 0)), None);
    }

    #[test]
    fn a_referee_that_refuses_everything_is_never_sent_the_same_attack_twice() {
        // Whatever the reason, each refusal removes what was refused, so the
        // draws run out instead of looping.
        for (number, reason) in [
            AttackRefusalReason::KindUnavailable,
            AttackRefusalReason::TargetNotAllowed,
            AttackRefusalReason::InvalidIntensity,
            AttackRefusalReason::OutOfBounds,
        ]
        .into_iter()
        .enumerate()
        {
            let mut allowed = AllowedFaults::from_briefing(&full_briefing_without(None));
            let mut submitted: HashSet<Combination> = HashSet::new();
            let mut attempt = 0;
            let seed = u64::try_from(number).unwrap();

            while let Some(attack) = allowed.draw(&mut DrawRng::for_attempt(seed, 1, attempt)) {
                assert!(submitted.insert(combination(&attack)), "{attack:?}");
                allowed.refuse(&attack, reason);
                attempt += 1;
                assert!(attempt <= 21, "more refusals than kinds and targets");
            }
            assert!(allowed.is_empty());
        }
    }

    #[test]
    fn refusing_an_attack_that_was_not_allowed_changes_nothing() {
        let mut allowed = AllowedFaults::from_briefing(&briefing(small_catalogue()));
        let before = allowed.clone();
        let stranger = Attack {
            kind: FaultKind::MemoryStress,
            target: Service::Gateway,
            intensity: Some(1),
            justification: String::new(),
            second: None,
        };

        allowed.refuse(&stranger, AttackRefusalReason::KindUnavailable);
        allowed.refuse(&stranger, AttackRefusalReason::TargetNotAllowed);

        assert_eq!(allowed, before);
    }

    // Golden sequences.

    #[test]
    fn the_attacks_of_a_seed_are_pinned() {
        // A change of the generator, of the derivation of the streams, of
        // the canonical order or of the order of the draws changes these
        // lines, and with them the meaning of every recorded seed.
        let lines: Vec<String> = (1..=12)
            .map(|round| {
                let attack = attack_for_round(42, round, &full_briefing_without(None)).unwrap();
                match attack.intensity {
                    Some(intensity) => format!("{} {} {intensity}", attack.kind, attack.target),
                    None => format!("{} {}", attack.kind, attack.target),
                }
            })
            .collect();

        assert_eq!(lines, GOLDEN_SEED_42);
    }

    const GOLDEN_SEED_42: [&str; 12] = [
        "pod_kill notifier",
        "memory_stress notifier 483",
        "cpu_stress notifier 67",
        "packet_loss notifier 32",
        "memory_stress gateway 245",
        "bad_config tasks",
        "packet_loss notifier 16",
        "scale_to_zero notifier",
        "pod_kill tasks",
        "network_latency tasks 522",
        "pod_kill notifier",
        "memory_stress notifier 434",
    ];

    #[test]
    fn the_attacks_of_a_game_with_the_no_repeat_rule_are_pinned() {
        // As a referee builds the briefings: the kind of the previous round
        // is not available.
        let mut previous = None;
        let mut lines = Vec::new();
        for round in 1..=12 {
            let briefing = full_briefing_without(previous);
            let attack = attack_for_round(0xC0FF_EE00, round, &briefing).unwrap();
            assert_ne!(Some(attack.kind), previous);
            lines.push(match attack.intensity {
                Some(intensity) => format!("{} {} {intensity}", attack.kind, attack.target),
                None => format!("{} {}", attack.kind, attack.target),
            });
            previous = Some(attack.kind);
        }

        assert_eq!(lines, GOLDEN_GAME);
    }

    #[test]
    fn attack_for_round_is_the_first_attempt_of_the_round() {
        let briefing = full_briefing_without(None);
        let allowed = AllowedFaults::from_briefing(&briefing);

        for round in 1..=50 {
            assert_eq!(
                attack_for_round(9, round, &briefing),
                allowed.draw(&mut DrawRng::for_attempt(9, round, 0))
            );
        }
    }

    #[test]
    fn different_seeds_give_different_games() {
        let briefing = full_briefing_without(None);
        let game = |seed| -> Vec<Attack> {
            (1..=20)
                .map(|round| attack_for_round(seed, round, &briefing).unwrap())
                .collect()
        };

        assert_eq!(game(1), game(1));
        assert_ne!(game(1), game(2));
        assert_ne!(game(0), game(u64::MAX));
    }

    #[test]
    fn the_verdict_helper_follows_the_contract() {
        // Guards the test double itself against the answers of the contract.
        let briefing = briefing(small_catalogue());
        let attack = |kind, target, intensity| Attack {
            kind,
            target,
            intensity,
            justification: String::new(),
            second: None,
        };
        let verdict = |attack: &Attack| match referee_verdict(&briefing, attack) {
            Ok(()) => AttackVerdict::Accepted,
            Err(reason) => AttackVerdict::Refused {
                reason,
                message: String::new(),
            },
        };
        let reason = |attack: &Attack| referee_verdict(&briefing, attack).err();
        let latency = FaultKind::NetworkLatency;

        assert!(verdict(&attack(latency, Service::Tasks, Some(2))).is_accepted());
        assert_eq!(
            reason(&attack(FaultKind::PacketLoss, Service::Tasks, Some(2))),
            Some(AttackRefusalReason::KindUnavailable)
        );
        assert_eq!(
            reason(&attack(latency, Service::Notifier, Some(2))),
            Some(AttackRefusalReason::TargetNotAllowed)
        );
        assert_eq!(
            reason(&attack(latency, Service::Tasks, None)),
            Some(AttackRefusalReason::InvalidIntensity)
        );
        assert_eq!(
            reason(&attack(latency, Service::Tasks, Some(4))),
            Some(AttackRefusalReason::OutOfBounds)
        );
    }
}
