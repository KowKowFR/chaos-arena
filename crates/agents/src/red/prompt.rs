//! Red's system prompt: its versions, their identifiers and their texts.
//!
//! The prompt texts live in `crates/agents/prompts/` as `red-v<N>.md` and are
//! embedded at compile time. As for Blue, a version is frozen once it is
//! merged: a change of wording is a new file and a new [`RedPromptVersion`]
//! variant, so that a result recorded with a version identifier always
//! points at the same text. `prompts/README.md` describes the rule.
//!
//! Unlike Blue's, Red's prompt has no placeholder. It explains the game;
//! everything that changes from one round to the next (the catalogue with its
//! bounds, the state of the cluster, the history) comes in the message that
//! opens Red's turn, built from the briefing by
//! [`opening_message`](super::opening_message). The system prompt is
//! therefore the same, byte for byte, in every round.
//!
//! ```
//! use agents::red::prompt::RedPromptVersion;
//!
//! let version = RedPromptVersion::DEFAULT;
//! assert_eq!(version.id(), "red-v5");
//! assert!(version.text().contains("`submit_attack`"));
//! assert!(version.observes());
//! ```

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

use crate::blue_prompt::fnv1a_64;

/// A version of Red's system prompt.
///
/// Each variant is one file of `crates/agents/prompts/`. Versions coexist so
/// that they can be compared, and none is ever edited after it is merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RedPromptVersion {
    /// `prompts/red-v1.md`: the goal (an attack that hurts and that Blue is
    /// slow to diagnose), what Blue can do, the eight faults, how to read the
    /// briefing and the shape of the answer.
    V1,
    /// `prompts/red-v2.md`: Red observes the cluster with the observation
    /// tools before it attacks, aims for the most damaging attack and the
    /// hardest to diagnose, prefers the top of the bounds, and sets out its
    /// criteria in its text, which spectators read once the round is over
    /// (issue #201).
    V2,
    /// `prompts/red-v3.md`: `red-v2` with every sentence for the spectators
    /// in French, and the eight faults described as they were measured on
    /// the staging cluster, with how Blue repairs each (issue #194).
    V3,
    /// `prompts/red-v4.md`: `red-v3` with combined attacks: two faults in
    /// one attack, the pair rules, and when a combination pays (issue #208).
    V4,
    /// `prompts/red-v5.md`: `red-v4` with a factual section on the context
    /// of the exercise (the owner's own cluster, a demonstration application,
    /// a bounded catalogue of faults the referee applies and removes), after
    /// Claude Opus 5.5 declined to choose any attack with `red-v4` in the
    /// head-to-head of 2026-12-09.
    V5,
}

impl RedPromptVersion {
    /// Every version, oldest first.
    pub const ALL: [Self; 5] = [Self::V1, Self::V2, Self::V3, Self::V4, Self::V5];

    /// The version the agent uses when its configuration names none:
    /// `red-v3`. `red-v2` was the first that observes (`red-v1` played mild
    /// attacks without looking at the cluster and lost every round of the
    /// tournament of 2026-12-08); `red-v3` keeps its method, writes for the
    /// spectators in French and describes the faults as measured (issue
    /// #194). The default is `red-v4`, which may also combine two faults:
    /// the owner asked for a Red that is really dangerous after Red lost
    /// every round of the test tournament of 2026-12-09 (issue #208). The
    /// default is `red-v5`, which states the context of the exercise, as
    /// Claude Opus 5.5 declined to choose any attack with `red-v4`.
    pub const DEFAULT: Self = Self::V5;

    /// The identifier of this version: the name of its file without the
    /// extension, e.g. `"red-v1"`. Record it with every result produced with
    /// the prompt.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::V1 => "red-v1",
            Self::V2 => "red-v2",
            Self::V3 => "red-v3",
            Self::V4 => "red-v4",
            Self::V5 => "red-v5",
        }
    }

    /// The system prompt of this version, as it is in its file.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::V1 => include_str!("../../prompts/red-v1.md"),
            Self::V2 => include_str!("../../prompts/red-v2.md"),
            Self::V3 => include_str!("../../prompts/red-v3.md"),
            Self::V4 => include_str!("../../prompts/red-v4.md"),
            Self::V5 => include_str!("../../prompts/red-v5.md"),
        }
    }

    /// Whether this version observes the cluster before it attacks: the
    /// agent then gives its model the observation tools besides
    /// `submit_attack`, and tells it what it has left of them. `red-v1`
    /// knows no tool but `submit_attack`.
    #[must_use]
    pub const fn observes(self) -> bool {
        match self {
            Self::V1 => false,
            Self::V2 | Self::V3 | Self::V4 | Self::V5 => true,
        }
    }

    /// Whether this version may combine two faults in one attack: the
    /// agent then offers the `second` fault of `submit_attack` and shows the
    /// pair rules of the briefing. Before `red-v4`, an attack is one fault.
    #[must_use]
    pub const fn combines(self) -> bool {
        matches!(self, Self::V4 | Self::V5)
    }

    /// A fingerprint of [`text`](Self::text): 16 hexadecimal digits that
    /// change whenever one byte of the text changes, computed like Blue's.
    ///
    /// The unit tests pin the fingerprint of every version, which is what
    /// keeps a merged version frozen. It is not a cryptographic hash.
    #[must_use]
    pub fn fingerprint(self) -> String {
        format!("{:016x}", fnv1a_64(self.text().as_bytes()))
    }
}

impl fmt::Display for RedPromptVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

impl FromStr for RedPromptVersion {
    type Err = UnknownRedPromptVersion;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|version| version.id() == id)
            .ok_or_else(|| UnknownRedPromptVersion(id.to_owned()))
    }
}

/// Error returned when a string is not the identifier of a
/// [`RedPromptVersion`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown Red prompt version: `{0}`")]
pub struct UnknownRedPromptVersion(pub String);

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use common::agent_api::AttackRefusalReason;
    use common::{DiagnosisOutcome, FaultKind, Service, ToolName};

    use super::{RedPromptVersion, UnknownRedPromptVersion};
    use crate::red::answer::{ATTACK_FIELDS, SECOND, SUBMIT_ATTACK};

    /// The sentence that states the language rule in every prompt that
    /// writes for the spectators in French.
    const FRENCH_RULE: &str = "Every sentence you write for them is in natural, fluent French";

    /// Code terms a prompt may use besides the vocabulary of `common`: the
    /// tool of the answer, its fields, and the JSON value of an intensity a
    /// kind does not take.
    fn other_code_terms() -> BTreeSet<&'static str> {
        let mut terms = BTreeSet::from([SUBMIT_ATTACK, "null", SECOND]);
        terms.extend(ATTACK_FIELDS);
        terms
    }

    /// The wire names a version has to spell: the whole [`vocabulary`],
    /// but `pair_not_allowed` only for the versions that combine faults.
    fn vocabulary_of(version: RedPromptVersion) -> BTreeSet<String> {
        let mut names = vocabulary();
        if !version.combines() {
            names.remove(AttackRefusalReason::PairNotAllowed.as_str());
        }
        names
    }

    /// The wire names a prompt has to spell exactly, taken from `common` so
    /// that a renamed service, fault kind, refusal reason, grade or Blue tool
    /// fails these tests.
    fn vocabulary() -> BTreeSet<String> {
        let mut names = BTreeSet::new();

        names.extend(Service::ALL.map(|service| service.as_str().to_owned()));
        names.extend(FaultKind::ALL.map(|kind| kind.as_str().to_owned()));
        names.extend(AttackRefusalReason::ALL.map(|reason| reason.as_str().to_owned()));
        names.extend(DiagnosisOutcome::ALL.map(|outcome| outcome.as_str().to_owned()));
        names.extend(ToolName::KNOWN.map(|tool| tool.as_str().to_owned()));

        names
    }

    /// The pieces of `text` written between backticks.
    fn code_spans(text: &str) -> Vec<&str> {
        text.split('`').skip(1).step_by(2).collect()
    }

    #[test]
    fn version_identifiers_are_stable() {
        assert_eq!(RedPromptVersion::V1.id(), "red-v1");
        assert_eq!(RedPromptVersion::V1.to_string(), "red-v1");
        assert_eq!(RedPromptVersion::V2.id(), "red-v2");
        assert_eq!(RedPromptVersion::V3.id(), "red-v3");
        assert_eq!(RedPromptVersion::V4.id(), "red-v4");
        assert_eq!(RedPromptVersion::V5.id(), "red-v5");
        assert_eq!(RedPromptVersion::DEFAULT, RedPromptVersion::V5);
    }

    /// `red-v5` is `red-v4` with the context of the exercise, and nothing
    /// else.
    #[test]
    fn v5_adds_only_the_context_to_v4() {
        let v4 = RedPromptVersion::V4.text();
        let v5 = RedPromptVersion::V5.text();
        let start = v5.find("\n\n## Context\n").unwrap();
        let end = v5.find("\n\n## Your goal").unwrap();
        assert_eq!(format!("{}{}", &v5[..start], &v5[end..]), v4);
        assert!(v5[start..end].contains("demonstration application"));
    }

    #[test]
    fn only_the_versions_that_explain_the_tools_observe() {
        assert!(!RedPromptVersion::V1.observes());
        assert!(RedPromptVersion::V2.observes());
        assert!(RedPromptVersion::V3.observes());
        for version in RedPromptVersion::ALL {
            assert_eq!(
                version.text().contains("12 observation calls"),
                version.observes(),
                "{version}"
            );
        }
    }

    #[test]
    fn version_identifiers_are_unique_and_parse_back() {
        let ids: BTreeSet<&str> = RedPromptVersion::ALL
            .iter()
            .map(|version| version.id())
            .collect();
        assert_eq!(ids.len(), RedPromptVersion::ALL.len());

        for version in RedPromptVersion::ALL {
            assert_eq!(version.id().parse::<RedPromptVersion>(), Ok(version));
        }
    }

    #[test]
    fn unknown_version_identifiers_are_rejected() {
        let error = "red-v0".parse::<RedPromptVersion>().unwrap_err();

        assert_eq!(error, UnknownRedPromptVersion("red-v0".to_owned()));
        assert_eq!(error.to_string(), "unknown Red prompt version: `red-v0`");
        assert!("Red-V1".parse::<RedPromptVersion>().is_err());
        assert!("blue-v1".parse::<RedPromptVersion>().is_err());
    }

    /// A merged prompt is frozen: results are traced back to it by its
    /// identifier. If this test fails because the text of an existing version
    /// was edited, restore the file and add the new text as the next version
    /// (see `prompts/README.md`). Only a version that has never been merged
    /// may have its fingerprint updated here.
    #[test]
    fn merged_versions_are_frozen() {
        let fingerprints: Vec<(&str, String)> = RedPromptVersion::ALL
            .iter()
            .map(|version| (version.id(), version.fingerprint()))
            .collect();

        assert_eq!(
            fingerprints,
            [
                ("red-v1", "3eed9ce2970db4f9".to_owned()),
                ("red-v2", "3d1d6502888827b3".to_owned()),
                ("red-v3", "4c5dc31cca348db5".to_owned()),
                ("red-v4", "e0968cea49295a06".to_owned()),
                ("red-v5", "5c3b6be3eec592b1".to_owned()),
            ]
        );
    }

    /// From `red-v3`, everything Red writes for the spectators is in French,
    /// while the instructions stay in English.
    #[test]
    fn prompts_from_v3_ask_for_french() {
        for version in RedPromptVersion::ALL {
            let text = version.text();
            let asks = text.contains(FRENCH_RULE)
                && text.contains("This rule has no exception.")
                && text.contains("`justification`")
                && text.contains("never translated");

            assert_eq!(asks, version >= RedPromptVersion::V3, "{version}");
        }
        assert!(RedPromptVersion::DEFAULT.text().contains(FRENCH_RULE));
    }

    #[test]
    fn prompts_spell_the_vocabulary_of_common() {
        for version in RedPromptVersion::ALL {
            let spans: BTreeSet<&str> = code_spans(version.text()).into_iter().collect();

            for name in vocabulary_of(version) {
                assert!(
                    spans.contains(name.as_str()),
                    "{version} never writes `{name}`"
                );
            }
        }
    }

    #[test]
    fn prompts_use_no_code_term_outside_the_vocabulary() {
        let vocabulary = vocabulary();
        let others = other_code_terms();

        for version in RedPromptVersion::ALL {
            for span in code_spans(version.text()) {
                assert!(
                    vocabulary.contains(span) || others.contains(span),
                    "{version} writes `{span}`, which is neither a name `common` defines nor part \
                     of the answer"
                );
            }
        }
    }

    #[test]
    fn prompts_name_the_tool_and_every_field_of_the_answer() {
        for version in RedPromptVersion::ALL {
            let spans: BTreeSet<&str> = code_spans(version.text()).into_iter().collect();

            assert!(spans.contains(SUBMIT_ATTACK), "{version}");
            for field in ATTACK_FIELDS {
                assert!(spans.contains(field), "{version} never names `{field}`");
            }
        }
    }

    #[test]
    fn prompts_have_balanced_backticks_and_no_placeholder() {
        for version in RedPromptVersion::ALL {
            let text = version.text();

            assert_eq!(
                text.matches('`').count() % 2,
                0,
                "{version} has an unpaired backtick"
            );
            // Red's prompt is sent as it is: a placeholder would reach the
            // model unfilled.
            assert!(!text.contains("{{") && !text.contains("}}"), "{version}");
        }
    }

    #[test]
    fn fingerprints_follow_the_text() {
        for version in RedPromptVersion::ALL {
            let fingerprint = version.fingerprint();

            assert_eq!(fingerprint.len(), 16);
            assert!(fingerprint.chars().all(|c| c.is_ascii_hexdigit()));
            assert_eq!(fingerprint, version.fingerprint());
        }
    }
}
