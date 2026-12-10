//! Blue's system prompt: its versions, its placeholders and their rendering.
//!
//! The prompt texts live in `crates/agents/prompts/` as `blue-v<N>.md` and are
//! embedded at compile time. A version is frozen once it is merged: a change
//! of wording is a new file and a new [`BluePromptVersion`] variant, so that a
//! result recorded with a version identifier always points at the same text.
//! `prompts/README.md` describes the rule.
//!
//! A prompt contains `{{name}}` placeholders for the facts of the game that are
//! decided outside this crate (thresholds, time limit, scoring). The agent
//! loop fills them from a [`BluePromptInput`]:
//!
//! ```
//! use std::time::Duration;
//!
//! use agents::blue_prompt::{BluePromptInput, BluePromptVersion};
//!
//! let input = BluePromptInput {
//!     round_time_limit: Duration::from_secs(600),
//!     error_rate_threshold: 0.01,
//!     latency_p95_threshold: Duration::from_millis(300),
//!     service_latency_series: "slo:service_latency_p95:30s".to_owned(),
//!     scoring_table: "Correct diagnosis: 50 points. Wrong diagnosis: -10 points.".to_owned(),
//! };
//!
//! let system_prompt = BluePromptVersion::DEFAULT.render(&input)?;
//! assert!(system_prompt.contains("10 minutes"));
//! # Ok::<(), agents::blue_prompt::BluePromptError>(())
//! ```
//!
//! The values of the example are illustrative; the real ones come from the
//! referee's configuration.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use thiserror::Error;

/// Opening delimiter of a placeholder.
const OPEN: &str = "{{";
/// Closing delimiter of a placeholder.
const CLOSE: &str = "}}";

/// A version of Blue's system prompt.
///
/// Each variant is one file of `crates/agents/prompts/`. Versions coexist so
/// that they can be compared, and none is ever edited after it is merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BluePromptVersion {
    /// `prompts/blue-v1.md`: the on-call method (confirm the symptom, find the
    /// faulty service, find the cause, take the smallest action, declare).
    V1,
    /// `prompts/blue-v2.md`: the method of `blue-v1`, with every sentence for
    /// the spectators in French, and the eight faults described as they were
    /// measured on the staging cluster, with the repair of each (issue #194).
    V2,
    /// `prompts/blue-v3.md`: `blue-v2` with combined attacks: one or two
    /// faults may be active, one declaration per fault, and the round goes on
    /// after a `correct` declaration while another fault is active (issue
    /// #208).
    V3,
    /// `prompts/blue-v4.md`: `blue-v3` for tournaments whose referee leaves
    /// the faults in place: after a `correct` declaration that says so, Blue
    /// repairs the service with its own actions until the SLOs are healthy.
    V4,
}

impl BluePromptVersion {
    /// Every version, oldest first.
    pub const ALL: [Self; 4] = [Self::V1, Self::V2, Self::V3, Self::V4];

    /// The version an agent uses when its configuration names none:
    /// `blue-v4`, which knows that a referee may leave the faults for Blue to
    /// repair, and like `blue-v3` that Red may combine two faults (issue
    /// #208), and like `blue-v2` writes for the spectators in French and
    /// knows the faults as measured (issue #194).
    pub const DEFAULT: Self = Self::V4;

    /// The identifier of this version: the name of its file without the
    /// extension, e.g. `"blue-v1"`. Record it with every result produced with
    /// the prompt.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::V1 => "blue-v1",
            Self::V2 => "blue-v2",
            Self::V3 => "blue-v3",
            Self::V4 => "blue-v4",
        }
    }

    /// The text of this version as it is in its file, placeholders included.
    #[must_use]
    pub const fn template(self) -> &'static str {
        match self {
            Self::V1 => include_str!("../prompts/blue-v1.md"),
            Self::V2 => include_str!("../prompts/blue-v2.md"),
            Self::V3 => include_str!("../prompts/blue-v3.md"),
            Self::V4 => include_str!("../prompts/blue-v4.md"),
        }
    }

    /// The placeholders this version uses. A version is frozen, so is its
    /// list: a placeholder added later belongs to later versions only.
    #[must_use]
    pub const fn placeholders(self) -> &'static [Placeholder] {
        match self {
            Self::V1 | Self::V2 | Self::V3 | Self::V4 => &Placeholder::ALL,
        }
    }

    /// A fingerprint of [`template`](Self::template): 16 hexadecimal digits
    /// that change whenever one byte of the text changes.
    ///
    /// The unit tests pin the fingerprint of every version, which is what
    /// keeps a merged version frozen. It is not a cryptographic hash.
    #[must_use]
    pub fn fingerprint(self) -> String {
        format!("{:016x}", fnv1a_64(self.template().as_bytes()))
    }

    /// Fills the placeholders of this version with `input` and returns the
    /// system prompt to send to the model.
    ///
    /// The result is the same for the same input, so it can be cached for as
    /// long as the input does not change.
    ///
    /// # Errors
    ///
    /// - [`BluePromptError::InvalidValue`] when a field of `input` cannot be
    ///   written into the prompt (see [`BluePromptInput`]).
    /// - [`BluePromptError::MissingPlaceholder`],
    ///   [`BluePromptError::UnknownPlaceholder`] or
    ///   [`BluePromptError::MalformedPlaceholder`] when the prompt file and
    ///   [`placeholders`](Self::placeholders) disagree. The unit tests rule
    ///   these out for every version that is compiled in.
    pub fn render(self, input: &BluePromptInput) -> Result<String, BluePromptError> {
        let values = input.values()?;
        render_template(self.id(), self.template(), self.placeholders(), &values)
    }
}

impl fmt::Display for BluePromptVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

impl FromStr for BluePromptVersion {
    type Err = UnknownBluePromptVersion;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|version| version.id() == id)
            .ok_or_else(|| UnknownBluePromptVersion(id.to_owned()))
    }
}

/// Error returned when a string is not the identifier of a
/// [`BluePromptVersion`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown Blue prompt version: `{0}`")]
pub struct UnknownBluePromptVersion(pub String);

/// A placeholder of Blue's prompt: a fact of the game that is decided outside
/// this crate and written into the prompt at runtime.
///
/// In a prompt file a placeholder is its [`name`](Self::name) between double
/// braces, e.g. `{{round_time_limit}}`. A version uses each placeholder of
/// its [`placeholders`](BluePromptVersion::placeholders) at least once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Placeholder {
    /// How long Blue has once the fault is active.
    RoundTimeLimit,
    /// The error rate above which the gateway error-rate SLO is breached.
    ErrorRateThreshold,
    /// The latency above which the gateway p95 latency SLO is breached.
    LatencyP95Threshold,
    /// The Prometheus series that holds the p95 latency of each service.
    ServiceLatencySeries,
    /// The scoring table of the tournament, as text.
    ScoringTable,
}

impl Placeholder {
    /// Every placeholder, in the order of the fields of [`BluePromptInput`].
    pub const ALL: [Self; 5] = [
        Self::RoundTimeLimit,
        Self::ErrorRateThreshold,
        Self::LatencyP95Threshold,
        Self::ServiceLatencySeries,
        Self::ScoringTable,
    ];

    /// The name of the placeholder as written in a prompt file, without the
    /// braces. It is also the name of its field in [`BluePromptInput`].
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::RoundTimeLimit => "round_time_limit",
            Self::ErrorRateThreshold => "error_rate_threshold",
            Self::LatencyP95Threshold => "latency_p95_threshold",
            Self::ServiceLatencySeries => "service_latency_series",
            Self::ScoringTable => "scoring_table",
        }
    }
}

impl fmt::Display for Placeholder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The values written into Blue's prompt, one field per [`Placeholder`].
///
/// They are rules of the game owned by other components (the referee's state
/// machine and scoring engine, the SLO recording rules). They are expected to
/// stay the same for a whole tournament, which keeps the rendered prompt
/// identical from one round to the next.
#[derive(Debug, Clone, PartialEq)]
pub struct BluePromptInput {
    /// How long Blue has once the fault is active. At least one millisecond.
    /// Written as `10 minutes`, `90 seconds` or `1500 ms`.
    pub round_time_limit: Duration,
    /// The share of failed gateway requests above which the error-rate SLO is
    /// breached, as a ratio: `0.01` is 1 %. From `0.0001` up to, but not including,
    /// `1`. Written as a percentage (`1%`).
    pub error_rate_threshold: f64,
    /// The gateway p95 latency above which the latency SLO is breached. At
    /// least one millisecond. Written like the time limit (`300 ms`).
    pub latency_p95_threshold: Duration,
    /// The Prometheus series, or selector, that holds the p95 latency of each
    /// service. One line, without backticks: the prompt shows it as code.
    pub service_latency_series: String,
    /// The scoring table of the tournament as plain text: what each outcome
    /// earns or costs. May span several lines; must not be empty.
    pub scoring_table: String,
}

impl BluePromptInput {
    /// Checks every field and returns the text to write for each placeholder.
    fn values(&self) -> Result<[(Placeholder, String); 5], BluePromptError> {
        let round_time_limit = format_duration(self.round_time_limit)
            .ok_or_else(|| invalid(Placeholder::RoundTimeLimit, "shorter than one millisecond"))?;

        let error_rate_threshold =
            format_percentage(self.error_rate_threshold).ok_or_else(|| {
                invalid(
                    Placeholder::ErrorRateThreshold,
                    "not a ratio between 0.0001 and 1",
                )
            })?;

        let latency_p95_threshold =
            format_duration(self.latency_p95_threshold).ok_or_else(|| {
                invalid(
                    Placeholder::LatencyP95Threshold,
                    "shorter than one millisecond",
                )
            })?;

        let service_latency_series = checked_text(
            Placeholder::ServiceLatencySeries,
            &self.service_latency_series,
        )?;
        if service_latency_series.contains(['\n', '\r']) {
            return Err(invalid(
                Placeholder::ServiceLatencySeries,
                "spans several lines",
            ));
        }
        if service_latency_series.contains('`') {
            return Err(invalid(
                Placeholder::ServiceLatencySeries,
                "contains a backtick",
            ));
        }

        let scoring_table = checked_text(Placeholder::ScoringTable, &self.scoring_table)?;

        Ok([
            (Placeholder::RoundTimeLimit, round_time_limit),
            (Placeholder::ErrorRateThreshold, error_rate_threshold),
            (Placeholder::LatencyP95Threshold, latency_p95_threshold),
            (
                Placeholder::ServiceLatencySeries,
                service_latency_series.to_owned(),
            ),
            (Placeholder::ScoringTable, scoring_table.to_owned()),
        ])
    }
}

/// Why Blue's prompt could not be rendered.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BluePromptError {
    /// A field of [`BluePromptInput`] cannot be written into the prompt.
    #[error("invalid value for the placeholder `{placeholder}`: {reason}")]
    InvalidValue {
        /// The placeholder the value was meant for.
        placeholder: Placeholder,
        /// What is wrong with the value.
        reason: &'static str,
    },
    /// The prompt file never uses a placeholder its version is declared to
    /// use: the text has lost a fact it is supposed to state.
    #[error("the prompt `{version}` does not use the placeholder `{placeholder}`")]
    MissingPlaceholder {
        /// The identifier of the prompt version.
        version: String,
        /// The placeholder that is absent from the text.
        placeholder: Placeholder,
    },
    /// The prompt file uses a placeholder the loader does not know.
    #[error("the prompt `{version}` uses the unknown placeholder `{name}`")]
    UnknownPlaceholder {
        /// The identifier of the prompt version.
        version: String,
        /// The name found between the braces.
        name: String,
    },
    /// The prompt file has a `{{` without its `}}`, or a `}}` without its
    /// `{{`.
    #[error("the prompt `{version}` has unbalanced placeholder braces")]
    MalformedPlaceholder {
        /// The identifier of the prompt version.
        version: String,
    },
}

fn invalid(placeholder: Placeholder, reason: &'static str) -> BluePromptError {
    BluePromptError::InvalidValue {
        placeholder,
        reason,
    }
}

/// Trims a free-text value and rejects what would damage the prompt: an empty
/// text, or one that carries placeholder braces of its own.
fn checked_text(placeholder: Placeholder, value: &str) -> Result<&str, BluePromptError> {
    let value = value.trim();

    if value.is_empty() {
        return Err(invalid(placeholder, "empty"));
    }
    if value.contains(OPEN) || value.contains(CLOSE) {
        return Err(invalid(placeholder, "contains placeholder braces"));
    }

    Ok(value)
}

/// Replaces every `{{name}}` of `template` with its value and checks that
/// each placeholder of `expected` was used.
///
/// Values are written as they are and never scanned again, so the text of a
/// value cannot introduce a placeholder.
fn render_template(
    version: &str,
    template: &str,
    expected: &[Placeholder],
    values: &[(Placeholder, String)],
) -> Result<String, BluePromptError> {
    let malformed = || BluePromptError::MalformedPlaceholder {
        version: version.to_owned(),
    };

    let mut rendered = String::with_capacity(template.len());
    let mut used = Vec::with_capacity(values.len());
    let mut rest = template;

    while let Some((before, after_open)) = rest.split_once(OPEN) {
        if before.contains(CLOSE) {
            return Err(malformed());
        }
        let (name, after_close) = after_open.split_once(CLOSE).ok_or_else(malformed)?;
        if name.contains(OPEN) {
            return Err(malformed());
        }

        let (placeholder, value) = values
            .iter()
            .find(|(placeholder, _)| placeholder.name() == name)
            .ok_or_else(|| BluePromptError::UnknownPlaceholder {
                version: version.to_owned(),
                name: name.to_owned(),
            })?;

        rendered.push_str(before);
        rendered.push_str(value);
        used.push(*placeholder);
        rest = after_close;
    }

    if rest.contains(CLOSE) {
        return Err(malformed());
    }
    rendered.push_str(rest);

    match expected
        .iter()
        .find(|placeholder| !used.contains(placeholder))
    {
        Some(placeholder) => Err(BluePromptError::MissingPlaceholder {
            version: version.to_owned(),
            placeholder: *placeholder,
        }),
        None => Ok(rendered),
    }
}

/// Writes a duration the way the prompt states it: whole minutes, else whole
/// seconds, else milliseconds. `None` under one millisecond.
fn format_duration(duration: Duration) -> Option<String> {
    let millis = duration.as_millis();

    let (count, unit) = match millis {
        0 => return None,
        _ if millis.is_multiple_of(60_000) => (millis / 60_000, "minute"),
        _ if millis.is_multiple_of(1_000) => (millis / 1_000, "second"),
        _ => return Some(format!("{millis} ms")),
    };

    let plural = if count == 1 { "" } else { "s" };
    Some(format!("{count} {unit}{plural}"))
}

/// Writes a ratio as a percentage with at most two decimals (`0.005` is
/// `0.5%`). `None` outside `0.0001..1`, where the result would be `0%`,
/// meaningless or not a number.
fn format_percentage(ratio: f64) -> Option<String> {
    if !(0.0001..1.0).contains(&ratio) {
        return None;
    }

    let percentage = format!("{:.2}", ratio * 100.0);
    let percentage = percentage.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{percentage}%"))
}

/// 64-bit FNV-1a: small, dependency-free and identical on every platform and
/// toolchain, which the hashers of the standard library do not promise.
/// Red's prompt versions are fingerprinted with it too.
pub(crate) fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    bytes.iter().fold(OFFSET_BASIS, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use common::{DiagnosisOutcome, FaultKind, RefusalReason, Service, ToolName};

    use super::{
        fnv1a_64, format_duration, format_percentage, render_template, BluePromptError,
        BluePromptInput, BluePromptVersion, Placeholder, UnknownBluePromptVersion, CLOSE, OPEN,
    };

    /// Code terms a prompt may use besides the vocabulary of `common`.
    const OTHER_CODE_TERMS: [&str; 5] = [
        "arena",
        "service",
        "/api/tasks",
        "slo:gateway_error_rate:30s",
        "slo:gateway_latency_p95:30s",
    ];

    /// The sentence that states the language rule in every prompt that
    /// writes for the spectators in French.
    const FRENCH_RULE: &str = "Every sentence you write for them is in natural, fluent French";

    fn input() -> BluePromptInput {
        BluePromptInput {
            round_time_limit: Duration::from_secs(600),
            error_rate_threshold: 0.01,
            latency_p95_threshold: Duration::from_millis(300),
            service_latency_series: "slo:service_latency_p95:30s".to_owned(),
            scoring_table: "Correct diagnosis: 50 points.\nWrong diagnosis: -10 points.".to_owned(),
        }
    }

    fn values(pairs: &[(Placeholder, &str)]) -> Vec<(Placeholder, String)> {
        pairs
            .iter()
            .map(|(placeholder, value)| (*placeholder, (*value).to_owned()))
            .collect()
    }

    /// The wire names a prompt has to spell exactly, taken from `common` so
    /// that a renamed service, fault kind or tool fails these tests.
    fn vocabulary() -> BTreeSet<String> {
        let mut names = BTreeSet::new();

        names.extend(Service::ALL.map(|service| service.as_str().to_owned()));
        names.extend(FaultKind::ALL.map(|kind| kind.as_str().to_owned()));
        names.extend(ToolName::KNOWN.map(|tool| tool.as_str().to_owned()));
        names.extend(RefusalReason::ALL.map(|reason| reason.as_str().to_owned()));
        names.extend(DiagnosisOutcome::ALL.map(|outcome| outcome.as_str().to_owned()));

        names
    }

    /// The pieces of `text` written between backticks.
    fn code_spans(text: &str) -> Vec<&str> {
        text.split('`').skip(1).step_by(2).collect()
    }

    #[test]
    fn version_identifiers_are_stable() {
        assert_eq!(BluePromptVersion::V1.id(), "blue-v1");
        assert_eq!(BluePromptVersion::V1.to_string(), "blue-v1");
        assert_eq!(BluePromptVersion::V2.id(), "blue-v2");
        assert_eq!(BluePromptVersion::V3.id(), "blue-v3");
        assert_eq!(BluePromptVersion::V4.id(), "blue-v4");
        assert_eq!(BluePromptVersion::DEFAULT, BluePromptVersion::V4);
    }

    #[test]
    fn version_identifiers_are_unique_and_parse_back() {
        let ids: BTreeSet<&str> = BluePromptVersion::ALL
            .iter()
            .map(|version| version.id())
            .collect();
        assert_eq!(ids.len(), BluePromptVersion::ALL.len());

        for version in BluePromptVersion::ALL {
            assert_eq!(version.id().parse::<BluePromptVersion>(), Ok(version));
        }
    }

    #[test]
    fn unknown_version_identifiers_are_rejected() {
        let error = "blue-v0".parse::<BluePromptVersion>().unwrap_err();

        assert_eq!(error, UnknownBluePromptVersion("blue-v0".to_owned()));
        assert_eq!(error.to_string(), "unknown Blue prompt version: `blue-v0`");
        assert!("Blue-V1".parse::<BluePromptVersion>().is_err());
    }

    /// A merged prompt is frozen: results are traced back to it by its
    /// identifier. If this test fails because the text of an existing version
    /// was edited, restore the file and add the new text as the next version
    /// (see `prompts/README.md`). Only a version that has never been merged
    /// may have its fingerprint updated here.
    #[test]
    fn merged_versions_are_frozen() {
        let fingerprints: Vec<(&str, String)> = BluePromptVersion::ALL
            .iter()
            .map(|version| (version.id(), version.fingerprint()))
            .collect();

        assert_eq!(
            fingerprints,
            [
                ("blue-v1", "25eee7ccc2479a48".to_owned()),
                ("blue-v2", "05947d02f4575aa0".to_owned()),
                ("blue-v3", "2b1bd42709ca674b".to_owned()),
                ("blue-v4", "ab4aaf7671611780".to_owned()),
            ]
        );
    }

    #[test]
    fn fingerprint_is_fnv1a_64() {
        // Reference values of the FNV-1a 64-bit hash.
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn every_version_uses_the_placeholders_it_declares() {
        for version in BluePromptVersion::ALL {
            for placeholder in version.placeholders() {
                let written = format!("{OPEN}{placeholder}{CLOSE}");
                assert!(
                    version.template().contains(&written),
                    "{version} does not use {written}"
                );
            }
        }

        assert_eq!(BluePromptVersion::V1.placeholders(), Placeholder::ALL);
        assert_eq!(BluePromptVersion::V2.placeholders(), Placeholder::ALL);
        assert_eq!(BluePromptVersion::V3.placeholders(), Placeholder::ALL);
    }

    #[test]
    fn render_writes_every_value() {
        for version in BluePromptVersion::ALL {
            let prompt = version.render(&input()).unwrap();

            for value in [
                "once the fault is active",
                "10 minutes",
                "under 1%",
                "under 300 ms",
                "`slo:service_latency_p95:30s`",
                "Correct diagnosis: 50 points.\nWrong diagnosis: -10 points.",
            ] {
                assert!(prompt.contains(value), "{version} misses `{value}`");
            }
        }
    }

    #[test]
    fn render_leaves_no_placeholder_syntax() {
        for version in BluePromptVersion::ALL {
            let prompt = version.render(&input()).unwrap();

            assert!(!prompt.contains(OPEN), "{version} still has `{OPEN}`");
            assert!(!prompt.contains(CLOSE), "{version} still has `{CLOSE}`");
            for placeholder in Placeholder::ALL {
                assert!(
                    !prompt.contains(placeholder.name()),
                    "{version} still names {placeholder}"
                );
            }
        }
    }

    #[test]
    fn render_only_changes_the_placeholders() {
        for version in BluePromptVersion::ALL {
            let prompt = version.render(&input()).unwrap();
            let first_placeholder = version.template().find(OPEN).unwrap();

            assert_eq!(
                &prompt[..first_placeholder],
                &version.template()[..first_placeholder]
            );
            assert_eq!(prompt, version.render(&input()).unwrap());
        }
    }

    /// From `blue-v2`, everything Blue writes for the spectators is in
    /// French, while the instructions stay in English.
    #[test]
    fn prompts_from_v2_ask_for_french() {
        for version in BluePromptVersion::ALL {
            let text = version.template();
            let asks = text.contains(FRENCH_RULE)
                && text.contains("This rule has no exception.")
                && text.contains("never translated");

            assert_eq!(asks, version >= BluePromptVersion::V2, "{version}");
        }
        assert!(BluePromptVersion::DEFAULT.template().contains(FRENCH_RULE));
    }

    #[test]
    fn prompts_spell_the_vocabulary_of_common() {
        for version in BluePromptVersion::ALL {
            let spans: BTreeSet<&str> = code_spans(version.template()).into_iter().collect();

            for name in vocabulary() {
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

        for version in BluePromptVersion::ALL {
            for span in code_spans(version.template()) {
                let is_placeholder = Placeholder::ALL
                    .iter()
                    .any(|placeholder| span == format!("{OPEN}{placeholder}{CLOSE}"));

                assert!(
                    vocabulary.contains(span) || OTHER_CODE_TERMS.contains(&span) || is_placeholder,
                    "{version} writes `{span}`, which is not a name `common` defines"
                );
            }
        }
    }

    #[test]
    fn backticks_are_balanced() {
        for version in BluePromptVersion::ALL {
            let backticks = version.template().matches('`').count();
            assert_eq!(backticks % 2, 0, "{version} has an unpaired backtick");
        }
    }

    #[test]
    fn placeholder_names_are_unique_snake_case() {
        let names: BTreeSet<&str> = Placeholder::ALL.iter().map(|p| p.name()).collect();
        assert_eq!(names.len(), Placeholder::ALL.len());

        for name in names {
            assert!(name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()));
        }
    }

    #[test]
    fn template_values_are_substituted_once() {
        let rendered = render_template(
            "test",
            "a {{round_time_limit}} b {{scoring_table}} c {{round_time_limit}}",
            &[Placeholder::RoundTimeLimit, Placeholder::ScoringTable],
            &values(&[
                (Placeholder::RoundTimeLimit, "X"),
                (Placeholder::ScoringTable, "round_time_limit"),
            ]),
        );

        assert_eq!(rendered, Ok("a X b round_time_limit c X".to_owned()));
    }

    #[test]
    fn template_without_an_expected_placeholder_is_an_error() {
        let known = values(&[
            (Placeholder::RoundTimeLimit, "X"),
            (Placeholder::ScoringTable, "Y"),
        ]);
        let template = "time: {{round_time_limit}}";

        let error = render_template(
            "test",
            template,
            &[Placeholder::RoundTimeLimit, Placeholder::ScoringTable],
            &known,
        )
        .unwrap_err();

        assert_eq!(
            error,
            BluePromptError::MissingPlaceholder {
                version: "test".to_owned(),
                placeholder: Placeholder::ScoringTable,
            }
        );
        assert_eq!(
            error.to_string(),
            "the prompt `test` does not use the placeholder `scoring_table`"
        );

        // A version that does not declare the placeholder is free not to use it.
        assert_eq!(
            render_template("test", template, &[Placeholder::RoundTimeLimit], &known),
            Ok("time: X".to_owned())
        );
    }

    #[test]
    fn template_with_an_unknown_placeholder_is_an_error() {
        let known = values(&[(Placeholder::RoundTimeLimit, "X")]);

        for (template, name) in [
            ("{{round_time_limit}} {{budget}}", "budget"),
            ("{{ round_time_limit }}", " round_time_limit "),
            ("{{Round_Time_Limit}}", "Round_Time_Limit"),
            ("{{}} {{round_time_limit}}", ""),
        ] {
            let error = render_template("test", template, &[], &known).unwrap_err();

            assert_eq!(
                error,
                BluePromptError::UnknownPlaceholder {
                    version: "test".to_owned(),
                    name: name.to_owned(),
                },
                "template `{template}`"
            );
        }
    }

    #[test]
    fn template_with_unbalanced_braces_is_an_error() {
        let known = values(&[(Placeholder::RoundTimeLimit, "X")]);

        for template in [
            "{{round_time_limit}} {{round_time_limit",
            "{{round_time_limit}} }}",
            "}} {{round_time_limit}}",
            "{{ {{round_time_limit}}",
        ] {
            assert_eq!(
                render_template("test", template, &[], &known),
                Err(BluePromptError::MalformedPlaceholder {
                    version: "test".to_owned(),
                }),
                "template `{template}`"
            );
        }
    }

    #[test]
    fn single_braces_are_plain_text() {
        let rendered = render_template(
            "test",
            "{service=\"tasks\"} {{round_time_limit}} {}",
            &[Placeholder::RoundTimeLimit],
            &values(&[(Placeholder::RoundTimeLimit, "X")]),
        );

        assert_eq!(rendered, Ok("{service=\"tasks\"} X {}".to_owned()));
    }

    #[test]
    fn invalid_values_are_rejected() {
        type Spoil = fn(&mut BluePromptInput);

        let cases: [(Spoil, Placeholder, &str); 11] = [
            (
                |input| input.round_time_limit = Duration::ZERO,
                Placeholder::RoundTimeLimit,
                "shorter than one millisecond",
            ),
            (
                |input| input.error_rate_threshold = 0.0,
                Placeholder::ErrorRateThreshold,
                "not a ratio between 0.0001 and 1",
            ),
            (
                |input| input.error_rate_threshold = 1.0,
                Placeholder::ErrorRateThreshold,
                "not a ratio between 0.0001 and 1",
            ),
            (
                |input| input.error_rate_threshold = -0.01,
                Placeholder::ErrorRateThreshold,
                "not a ratio between 0.0001 and 1",
            ),
            (
                |input| input.error_rate_threshold = f64::NAN,
                Placeholder::ErrorRateThreshold,
                "not a ratio between 0.0001 and 1",
            ),
            (
                |input| input.latency_p95_threshold = Duration::from_micros(999),
                Placeholder::LatencyP95Threshold,
                "shorter than one millisecond",
            ),
            (
                |input| input.service_latency_series = "  ".to_owned(),
                Placeholder::ServiceLatencySeries,
                "empty",
            ),
            (
                |input| input.service_latency_series = "a\nb".to_owned(),
                Placeholder::ServiceLatencySeries,
                "spans several lines",
            ),
            (
                |input| input.service_latency_series = "a`b".to_owned(),
                Placeholder::ServiceLatencySeries,
                "contains a backtick",
            ),
            (
                |input| input.scoring_table = String::new(),
                Placeholder::ScoringTable,
                "empty",
            ),
            (
                |input| input.scoring_table = "see {{round_time_limit}}".to_owned(),
                Placeholder::ScoringTable,
                "contains placeholder braces",
            ),
        ];

        for (spoil, placeholder, reason) in cases {
            let mut input = input();
            spoil(&mut input);

            assert_eq!(
                BluePromptVersion::V1.render(&input),
                Err(BluePromptError::InvalidValue {
                    placeholder,
                    reason
                })
            );
        }
    }

    #[test]
    fn invalid_value_error_names_the_placeholder() {
        let error = BluePromptError::InvalidValue {
            placeholder: Placeholder::ScoringTable,
            reason: "empty",
        };

        assert_eq!(
            error.to_string(),
            "invalid value for the placeholder `scoring_table`: empty"
        );
    }

    #[test]
    fn free_text_values_are_trimmed() {
        let mut input = input();
        input.service_latency_series = "  slo:p95{service=\"tasks\"}\n".to_owned();
        input.scoring_table = "\n  Correct diagnosis: 50 points.  \n".to_owned();

        let prompt = BluePromptVersion::V1.render(&input).unwrap();

        assert!(prompt.contains("`slo:p95{service=\"tasks\"}`"));
        assert!(prompt.contains("\n\nCorrect diagnosis: 50 points.\n\n"));
    }

    #[test]
    fn durations_are_written_in_their_largest_whole_unit() {
        let cases = [
            (Duration::from_secs(600), "10 minutes"),
            (Duration::from_secs(60), "1 minute"),
            (Duration::from_secs(90), "90 seconds"),
            (Duration::from_secs(1), "1 second"),
            (Duration::from_millis(1500), "1500 ms"),
            (Duration::from_millis(300), "300 ms"),
            (Duration::from_millis(1), "1 ms"),
        ];

        for (duration, expected) in cases {
            assert_eq!(format_duration(duration).as_deref(), Some(expected));
        }

        assert_eq!(format_duration(Duration::ZERO), None);
        assert_eq!(format_duration(Duration::from_micros(999)), None);
    }

    #[test]
    fn ratios_are_written_as_percentages() {
        let cases = [
            (0.01, "1%"),
            (0.005, "0.5%"),
            (0.07, "7%"),
            (0.125, "12.5%"),
            (0.0001, "0.01%"),
            (0.5, "50%"),
        ];

        for (ratio, expected) in cases {
            assert_eq!(format_percentage(ratio).as_deref(), Some(expected));
        }

        for ratio in [0.0, 0.00009, 1.0, 1.5, -0.1, f64::NAN, f64::INFINITY] {
            assert_eq!(format_percentage(ratio), None, "ratio {ratio}");
        }
    }
}
