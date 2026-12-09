//! Red's answer: the tool its model submits an attack with, and the checks
//! that turn what the model wrote into an attack the briefing allows.
//!
//! The model is asked to call [`SUBMIT_ATTACK`] with automatic tool choice
//! (most models refuse a forced one), so the loop checks that it did. What it
//! calls the tool with is model output: [`read_attack`] checks the shape of
//! the input, then the attack against the briefing, in the order of the
//! referee's own checks, and lists every problem it finds so that one
//! correction can fix them all.

use std::fmt;

use common::agent_api::{AttackRefusalReason, CatalogueEntry, RedBriefing};
use common::{Attack, Fault, FaultKind, Service};
use serde_json::{json, Map, Value};
use thiserror::Error;

use crate::llm::ToolDefinition;
use crate::random_red::AllowedFaults;

/// The name of the tool Red's model submits its attack with.
pub const SUBMIT_ATTACK: &str = "submit_attack";

/// The longest justification accepted, in characters. One sentence that
/// spectators read on one line of the Live screen needs no more.
pub const MAX_JUSTIFICATION_CHARS: usize = 280;

const KIND: &str = "kind";
const TARGET: &str = "target";
const INTENSITY: &str = "intensity";
const JUSTIFICATION: &str = "justification";

/// The fields of the tool's input, those of [`Attack`], in its order.
pub const ATTACK_FIELDS: [&str; 4] = [KIND, TARGET, INTENSITY, JUSTIFICATION];

/// The optional field of a combined attack: its second fault, an object
/// with its own `kind`, `target` and `intensity`.
pub const SECOND: &str = "second";

/// The tool Red's model submits its attack with, for the round of
/// `briefing`.
///
/// Its schema has the four fields of [`Attack`], all required, and is
/// bounded by the briefing: `kind` lists the kinds `allowed` keeps, `target`
/// the services at least one of them may hit, and the description of
/// `intensity` gives the bounds and the unit of each kind. Per-kind targets
/// and bounds are not expressed as schema constraints: [`read_attack`]
/// checks them, and the opening message lists them.
///
/// The tool is not `strict`: strict tool use cannot express the bounds of
/// an intensity, it compiles every new schema on the round's clock (and this
/// one changes from one round to the next), and the checks run here whatever
/// the provider guarantees.
///
/// With `combines`, for a version that may combine two faults, the schema
/// also has the optional `second` fault, whose `kind` lists the kinds the
/// briefing marks combinable; without any, it has no `second`.
#[must_use]
pub fn submit_attack_tool(
    briefing: &RedBriefing,
    allowed: &AllowedFaults,
    combines: bool,
) -> ToolDefinition {
    let options = options(briefing, allowed);
    let kinds: Vec<&str> = options.iter().map(|(kind, _)| kind.as_str()).collect();
    let targets: Vec<&str> = Service::ALL
        .iter()
        .filter(|service| {
            options
                .iter()
                .any(|(_, entry)| entry.targets.contains(service))
        })
        .map(|service| service.as_str())
        .collect();

    let mut bounded = Vec::new();
    let mut without = Vec::new();
    for (kind, entry) in &options {
        match &entry.intensity {
            Some(bounds) => bounded.push(format!(
                "`{kind}` from {} to {} {}",
                bounds.min, bounds.max, bounds.unit
            )),
            None => without.push(format!("`{kind}`")),
        }
    }
    let mut intensity = String::from(
        "How hard the fault hits: a whole number in the unit of its kind, within its bounds, both \
         included",
    );
    if !bounded.is_empty() {
        intensity.push_str(&format!(" ({})", bounded.join(", ")));
    }
    intensity.push('.');
    if !without.is_empty() {
        intensity.push_str(&format!(
            " null for a kind that takes none ({}).",
            without.join(", ")
        ));
    }

    let combinable: Vec<&str> = briefing
        .catalogue
        .iter()
        .filter(|entry| combines && entry.combinable)
        .map(|entry| entry.kind.as_str())
        .collect();
    let description = if combinable.is_empty() {
        "Submits your attack for this round to the referee: one fault kind available in this \
         round, one of the services that kind may target, its intensity and a one-sentence \
         justification. Call it once. An error result means that nothing was applied: read the \
         reason, correct the attack and call the tool again."
    } else {
        "Submits your attack for this round to the referee: one fault kind available in this \
         round, one of the services that kind may target, its intensity and a one-sentence \
         justification; for a combined attack, the other fault in `second`. Call it once. An \
         error result means that nothing was applied: read the reason, correct the attack and \
         call the tool again."
    };

    let mut schema = json!({
            "type": "object",
            "properties": {
                KIND: {
                    "type": "string",
                    "enum": kinds,
                    "description": "The fault to inject: one of the kinds the catalogue makes \
                                    available in this round."
                },
                TARGET: {
                    "type": "string",
                    "enum": targets,
                    "description": "The service to inject it into: one of the targets the \
                                    catalogue lists for that kind."
                },
                INTENSITY: {
                    "anyOf": [{"type": "integer"}, {"type": "null"}],
                    "description": intensity
                },
                JUSTIFICATION: {
                    "type": "string",
                    "description": "One sentence, in plain words, saying why you chose this \
                                    attack. Spectators read it next to the attack once the round \
                                    is over."
                }
            },
            "required": ATTACK_FIELDS,
            "additionalProperties": false
    });
    if !combinable.is_empty() {
        schema["properties"][SECOND] = json!({
            "anyOf": [
                {
                    "type": "object",
                    "properties": {
                        KIND: {
                            "type": "string",
                            "enum": combinable,
                            "description": "The kind of the second fault: a kind the catalogue \
                                            marks combinable, other than the first one."
                        },
                        TARGET: {
                            "type": "string",
                            "enum": Service::ALL.map(Service::as_str),
                            "description": "The service of the second fault: one of the targets \
                                            the catalogue lists for that kind."
                        },
                        INTENSITY: {
                            "anyOf": [{"type": "integer"}, {"type": "null"}],
                            "description": "Its intensity, within the bounds of its kind; null \
                                            for a kind that takes none."
                        }
                    },
                    "required": [KIND, TARGET, INTENSITY],
                    "additionalProperties": false
                },
                {"type": "null"}
            ],
            "description": "Only for a combined attack: the second fault, applied together with \
                            the first, following the pair rules of the briefing. Leave it out, or \
                            null, for an attack of one fault."
        });
    }
    ToolDefinition::new(SUBMIT_ATTACK, description, schema)
}

/// The kinds `allowed` keeps, in its canonical order, with the catalogue
/// entry each was allowed from.
fn options<'a>(
    briefing: &'a RedBriefing,
    allowed: &AllowedFaults,
) -> Vec<(FaultKind, &'a CatalogueEntry)> {
    allowed
        .kinds()
        .filter_map(|kind| briefing.entry(kind).map(|entry| (kind, entry)))
        .collect()
}

/// One thing wrong with the input of a [`SUBMIT_ATTACK`] call. The text is
/// written for the model, which gets it back with the request to correct.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Problem {
    /// The input is not a JSON object.
    #[error("the input is not an object with the fields `kind`, `target`, `intensity` and `justification`")]
    NotAnObject,
    /// A required field is absent.
    #[error("`{field}` is missing")]
    Missing {
        /// The field.
        field: &'static str,
    },
    /// A field holds a value of the wrong type.
    #[error("`{field}` must be {expected}")]
    WrongType {
        /// The field.
        field: &'static str,
        /// What it must be, in words.
        expected: &'static str,
    },
    /// `kind` is not the name of a fault kind.
    #[error("`{name}` is not a fault kind")]
    UnknownKind {
        /// The name the model wrote.
        name: String,
    },
    /// `target` is not the name of a service.
    #[error("`{name}` is not a service")]
    UnknownService {
        /// The name the model wrote.
        name: String,
    },
    /// The kind cannot be chosen in this round: not in the catalogue, not
    /// available, or refused by the referee earlier in the round.
    #[error("`{kind}` is not available in this round; the available kinds are {}", list(.available))]
    KindUnavailable {
        /// The kind the model chose.
        kind: FaultKind,
        /// The kinds that can be chosen.
        available: Vec<FaultKind>,
    },
    /// The kind cannot be applied to that service.
    #[error("`{kind}` cannot target `{target}`; its targets are {}", list(.targets))]
    TargetNotAllowed {
        /// The kind the model chose.
        kind: FaultKind,
        /// The service the model chose.
        target: Service,
        /// The services the kind may target.
        targets: Vec<Service>,
    },
    /// The kind takes an intensity and none was given.
    #[error("`{kind}` needs an intensity from {min} to {max} {unit}")]
    MissingIntensity {
        /// The kind the model chose.
        kind: FaultKind,
        /// Lowest allowed value.
        min: u32,
        /// Highest allowed value.
        max: u32,
        /// The unit of the bounds.
        unit: String,
    },
    /// The kind takes no intensity and one was given.
    #[error("`{kind}` takes no intensity: set `intensity` to null")]
    UnexpectedIntensity {
        /// The kind the model chose.
        kind: FaultKind,
    },
    /// The intensity is outside the bounds of the kind.
    #[error("intensity {intensity} is out of bounds for `{kind}`: it must be from {min} to {max} {unit}")]
    OutOfBounds {
        /// The kind the model chose.
        kind: FaultKind,
        /// The intensity the model chose.
        intensity: u32,
        /// Lowest allowed value.
        min: u32,
        /// Highest allowed value.
        max: u32,
        /// The unit of the bounds.
        unit: String,
    },
    /// The referee refused this target for this kind earlier in the round.
    #[error("the referee refused `{kind}` on `{target}` earlier in this round")]
    RefusedEarlier {
        /// The kind the model chose.
        kind: FaultKind,
        /// The service the model chose.
        target: Service,
    },
    /// The justification is empty.
    #[error("the justification is empty")]
    EmptyJustification,
    /// The justification holds more than one sentence, or several lines.
    #[error("the justification must be one sentence on one line")]
    SeveralSentences,
    /// The justification is longer than [`MAX_JUSTIFICATION_CHARS`].
    #[error("the justification is {chars} characters long; the limit is {max}")]
    JustificationTooLong {
        /// Its length, in characters.
        chars: usize,
        /// The limit.
        max: usize,
    },
    /// `second` is neither an object nor `null`.
    #[error("`second` must be an object with `kind`, `target` and `intensity`, or null")]
    SecondNotAnObject,
    /// The kind of the second fault cannot be combined in this round.
    #[error("`{kind}` cannot be combined in this round; the combinable kinds are {}", list(.combinable))]
    KindNotCombinable {
        /// The kind the model chose.
        kind: FaultKind,
        /// The kinds that can be combined.
        combinable: Vec<FaultKind>,
    },
    /// The two faults of a combined attack are of the same kind.
    #[error("both faults are `{kind}`: a combined attack needs two different kinds")]
    SameKindTwice {
        /// The kind of both.
        kind: FaultKind,
    },
    /// A problem of the second fault.
    #[error("in `second`, {0}")]
    InSecond(Box<Problem>),
}

/// Why an answer of the model gave no attack to submit.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum InvalidAnswer {
    /// The model finished its turn without calling a tool.
    #[error("the model answered without calling `submit_attack`")]
    NoToolCall,
    /// The model called tools, none of them [`SUBMIT_ATTACK`].
    #[error("the model called `{name}` instead of `submit_attack`")]
    UnknownTool {
        /// The name of the first tool it called.
        name: String,
    },
    /// The model called [`SUBMIT_ATTACK`] with an attack that does not hold.
    #[error("the attack is invalid: {}", join(.problems))]
    Attack {
        /// Every problem found, never empty.
        problems: Vec<Problem>,
    },
    /// The model asked to observe once observing was over.
    #[error("the model asked to observe once it could not any more: {why}")]
    ObservationClosed {
        /// Why it could not.
        why: ObservationClosed,
    },
}

/// Why Red's observations of a turn are over: the agent runs none after
/// this, and tells the model to attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ObservationClosed {
    /// Red's tool calls of the round are spent.
    #[error("its observation calls are spent")]
    Calls,
    /// What is left of the turn is kept for the attack.
    #[error("the end of the turn is kept for the attack")]
    Time,
    /// The model observed in as many answers as a turn allows.
    #[error("it observed in as many answers as a turn allows")]
    Answers,
}

/// Reads the input of a [`SUBMIT_ATTACK`] call as an attack that `briefing`
/// allows and `allowed` still keeps.
///
/// The shape comes first: an object, with a known fault kind and service, a
/// whole number or `null` as intensity, and a string as justification. Then
/// the rules of the catalogue, in the order the referee applies them: the
/// kind is available, the target is one of its targets, the intensity is
/// given exactly when the kind takes one and lies within its bounds. Then
/// the referee's refusals of the round, which `allowed` reflects, and the
/// justification: one sentence on one line, at most
/// [`MAX_JUSTIFICATION_CHARS`] characters, trimmed.
///
/// A missing `intensity` reads as `null`, and a number written with a zero
/// fraction (`600.0`) as the whole number it is. Unknown fields are ignored.
///
/// # Errors
///
/// [`InvalidAnswer::Attack`] with every problem found.
pub fn read_attack(
    input: &Value,
    briefing: &RedBriefing,
    allowed: &AllowedFaults,
) -> Result<Attack, InvalidAnswer> {
    let Some(fields) = input.as_object() else {
        return Err(InvalidAnswer::Attack {
            problems: vec![Problem::NotAnObject],
        });
    };
    let mut problems = Vec::new();

    let kind = text_field(fields, KIND, &mut problems).and_then(|name| {
        let parsed = name.parse::<FaultKind>().ok();
        if parsed.is_none() {
            problems.push(Problem::UnknownKind {
                name: name.to_owned(),
            });
        }
        parsed
    });
    let target = text_field(fields, TARGET, &mut problems).and_then(|name| {
        let parsed = name.parse::<Service>().ok();
        if parsed.is_none() {
            problems.push(Problem::UnknownService {
                name: name.to_owned(),
            });
        }
        parsed
    });
    let intensity = intensity_field(fields, &mut problems);
    let justification = text_field(fields, JUSTIFICATION, &mut problems).map(str::trim);
    let mut second = second_field(fields, briefing, allowed, &mut problems);

    // The order of two faults does not matter: in a round that imposes its
    // kind, the imposed one may come second, and they are swapped.
    let available = |kind| allowed.kinds().any(|allowed| allowed == kind);
    let combinable = |kind| briefing.entry(kind).is_some_and(|entry| entry.combinable);
    let mut first = (kind, target, intensity);
    if let (Some(kind), Some(target), Some(intensity), Some(other)) =
        (kind, target, intensity, second)
    {
        if !available(kind) && available(other.kind) && combinable(kind) {
            first = (Some(other.kind), Some(other.target), Some(other.intensity));
            second = Some(Fault {
                kind,
                target,
                intensity,
            });
            if let Some(entry) = briefing.entry(kind) {
                let mut found = Vec::new();
                check_entry(kind, entry, Some(target), Some(intensity), &mut found);
                if !found.is_empty() {
                    second = None;
                }
                problems.extend(
                    found
                        .into_iter()
                        .map(|problem| Problem::InSecond(Box::new(problem))),
                );
            }
        }
    }
    let (kind, target, intensity) = first;

    if let Some(kind) = kind {
        check_rules(kind, target, intensity, briefing, allowed, &mut problems);
    }
    if let (Some(kind), Some(other)) = (kind, second) {
        if other.kind == kind {
            problems.push(Problem::SameKindTwice { kind });
        }
    }
    if let Some(justification) = justification {
        problems.extend(justification_problems(justification));
    }

    match (kind, target, intensity, justification) {
        (Some(kind), Some(target), Some(intensity), Some(justification)) if problems.is_empty() => {
            Ok(Attack {
                kind,
                target,
                intensity,
                justification: justification.to_owned(),
                second,
            })
        }
        _ => Err(InvalidAnswer::Attack { problems }),
    }
}

/// The second fault of a combined attack, checked against the catalogue
/// entry of its kind, which must be combinable, or available (the imposed
/// kind of a round, which the caller then puts first): `None` when `second`
/// is absent or `null`, or when it does not hold, after recording its
/// problems.
fn second_field(
    fields: &Map<String, Value>,
    briefing: &RedBriefing,
    allowed: &AllowedFaults,
    problems: &mut Vec<Problem>,
) -> Option<Fault> {
    let second = match fields.get(SECOND) {
        None | Some(Value::Null) => return None,
        Some(Value::Object(second)) => second,
        Some(_) => {
            problems.push(Problem::SecondNotAnObject);
            return None;
        }
    };
    let mut found = Vec::new();
    let kind = text_field(second, KIND, &mut found).and_then(|name| {
        let parsed = name.parse::<FaultKind>().ok();
        if parsed.is_none() {
            found.push(Problem::UnknownKind {
                name: name.to_owned(),
            });
        }
        parsed
    });
    let target = text_field(second, TARGET, &mut found).and_then(|name| {
        let parsed = name.parse::<Service>().ok();
        if parsed.is_none() {
            found.push(Problem::UnknownService {
                name: name.to_owned(),
            });
        }
        parsed
    });
    let intensity = intensity_field(second, &mut found);
    if let Some(kind) = kind {
        let available = allowed.kinds().any(|allowed| allowed == kind);
        match briefing
            .entry(kind)
            .filter(|entry| entry.combinable || available)
        {
            Some(entry) => {
                check_entry(kind, entry, target, intensity, &mut found);
            }
            None => found.push(Problem::KindNotCombinable {
                kind,
                combinable: briefing
                    .catalogue
                    .iter()
                    .filter(|entry| entry.combinable)
                    .map(|entry| entry.kind)
                    .collect(),
            }),
        }
    }
    let holds = found.is_empty();
    problems.extend(
        found
            .into_iter()
            .map(|problem| Problem::InSecond(Box::new(problem))),
    );
    match (kind, target, intensity) {
        (Some(kind), Some(target), Some(intensity)) if holds => Some(Fault {
            kind,
            target,
            intensity,
        }),
        _ => None,
    }
}

/// The string in `field`, or the problem that it is missing or not a
/// string.
fn text_field<'a>(
    fields: &'a Map<String, Value>,
    field: &'static str,
    problems: &mut Vec<Problem>,
) -> Option<&'a str> {
    match fields.get(field) {
        Some(Value::String(text)) => Some(text),
        None | Some(Value::Null) => {
            problems.push(Problem::Missing { field });
            None
        }
        Some(_) => {
            problems.push(Problem::WrongType {
                field,
                expected: "a string",
            });
            None
        }
    }
}

/// The intensity: `Some(None)` when absent or `null`, `Some(Some(n))` for a
/// whole number that fits, `None` after recording the problem.
fn intensity_field(
    fields: &Map<String, Value>,
    problems: &mut Vec<Problem>,
) -> Option<Option<u32>> {
    let value = match fields.get(INTENSITY) {
        None | Some(Value::Null) => return Some(None),
        Some(value) => value,
    };
    let whole = value.as_u64().or_else(|| {
        value
            .as_f64()
            .filter(|number| {
                number.fract() == 0.0 && *number >= 0.0 && *number <= f64::from(u32::MAX)
            })
            .map(|number| number as u64)
    });
    match whole.and_then(|number| u32::try_from(number).ok()) {
        Some(intensity) => Some(Some(intensity)),
        None => {
            problems.push(Problem::WrongType {
                field: INTENSITY,
                expected: "a whole number from 0, or null",
            });
            None
        }
    }
}

/// The rules of the catalogue for an attack of `kind`, in the referee's
/// order, then the refusals of the round.
fn check_rules(
    kind: FaultKind,
    target: Option<Service>,
    intensity: Option<Option<u32>>,
    briefing: &RedBriefing,
    allowed: &AllowedFaults,
    problems: &mut Vec<Problem>,
) {
    let entry = briefing
        .entry(kind)
        .filter(|_| allowed.kinds().any(|other| other == kind));
    let Some(entry) = entry else {
        problems.push(Problem::KindUnavailable {
            kind,
            available: allowed.kinds().collect(),
        });
        return;
    };

    let holds = check_entry(kind, entry, target, intensity, problems);

    // The catalogue says yes: what is left to say no is a refusal of the
    // referee earlier in the round, which took the target out of `allowed`.
    if let (true, Some(target), Some(intensity)) = (holds, target, intensity) {
        let attack = Attack {
            kind,
            target,
            intensity,
            justification: String::new(),
            second: None,
        };
        if !allowed.allows(&attack) {
            problems.push(Problem::RefusedEarlier { kind, target });
        }
    }
}

/// The rules of the catalogue entry of `kind` for one fault: its target,
/// then its intensity. Whether both hold.
fn check_entry(
    kind: FaultKind,
    entry: &CatalogueEntry,
    target: Option<Service>,
    intensity: Option<Option<u32>>,
    problems: &mut Vec<Problem>,
) -> bool {
    let mut holds = true;
    if let Some(target) = target {
        if !entry.targets.contains(&target) {
            holds = false;
            problems.push(Problem::TargetNotAllowed {
                kind,
                target,
                targets: in_service_order(&entry.targets),
            });
        }
    }
    if let Some(intensity) = intensity {
        let problem = match (&entry.intensity, intensity) {
            (None, None) => None,
            (None, Some(_)) => Some(Problem::UnexpectedIntensity { kind }),
            (Some(bounds), None) => Some(Problem::MissingIntensity {
                kind,
                min: bounds.min,
                max: bounds.max,
                unit: bounds.unit.clone(),
            }),
            (Some(bounds), Some(intensity)) if bounds.contains(intensity) => None,
            (Some(bounds), Some(intensity)) => Some(Problem::OutOfBounds {
                kind,
                intensity,
                min: bounds.min,
                max: bounds.max,
                unit: bounds.unit.clone(),
            }),
        };
        holds &= problem.is_none();
        problems.extend(problem);
    }
    holds
}

/// What is wrong with a justification, already trimmed: empty, more than
/// one sentence, too long. Empty when nothing is.
#[must_use]
pub fn justification_problems(justification: &str) -> Vec<Problem> {
    let mut problems = Vec::new();
    if justification.is_empty() {
        problems.push(Problem::EmptyJustification);
        return problems;
    }
    if several_sentences(justification) {
        problems.push(Problem::SeveralSentences);
    }
    let chars = justification.chars().count();
    if chars > MAX_JUSTIFICATION_CHARS {
        problems.push(Problem::JustificationTooLong {
            chars,
            max: MAX_JUSTIFICATION_CHARS,
        });
    }
    problems
}

/// Whether `text`, trimmed, holds a line break, or a sentence end followed
/// by more text: a `.`, `!` or `?`, possibly with more of them and closing
/// quotes or brackets, then a space and anything else.
///
/// An abbreviation such as "e.g." in the middle of a sentence reads as a
/// sentence end. The model is told and writes it otherwise; a decimal point
/// is not followed by a space and is not one.
fn several_sentences(text: &str) -> bool {
    if text.contains(['\n', '\r']) {
        return true;
    }
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !matches!(c, '.' | '!' | '?') {
            continue;
        }
        while chars
            .next_if(|next| {
                matches!(
                    next,
                    '.' | '!' | '?' | '"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}' | '\u{bb}'
                )
            })
            .is_some()
        {}
        if chars.peek().is_some_and(|next| next.is_whitespace())
            && chars.clone().any(|rest| !rest.is_whitespace())
        {
            return true;
        }
    }
    false
}

/// What the model is told after an answer that gave no attack: the text of
/// the tool result for an attack that does not hold, or of the user message
/// that follows an answer without a call.
#[must_use]
pub(super) fn correction(invalid: &InvalidAnswer) -> String {
    match invalid {
        InvalidAnswer::NoToolCall => format!(
            "You answered without calling `{SUBMIT_ATTACK}`, so nothing was submitted. Call \
             `{SUBMIT_ATTACK}` now with your attack for this round."
        ),
        InvalidAnswer::UnknownTool { name } => unknown_tool(name),
        InvalidAnswer::Attack { problems } => format!(
            "Not submitted, nothing was applied: {}. Correct the attack and call \
             `{SUBMIT_ATTACK}` again.",
            join(problems)
        ),
        InvalidAnswer::ObservationClosed { why } => observation_closed(*why, ""),
    }
}

/// What the model is told about an observation call that was not run because
/// observing is over: why, then `left` (what is left, when known).
#[must_use]
pub(super) fn observation_closed(why: ObservationClosed, left: &str) -> String {
    let reason = match why {
        ObservationClosed::Calls => "your observation calls are spent",
        ObservationClosed::Time => "the rest of your turn is kept for your attack",
        ObservationClosed::Answers => "you have observed as long as a turn allows",
    };
    let mut text = format!(
        "Not run, it cost nothing: {reason}. Decide now with what you have seen and call \
         `{SUBMIT_ATTACK}`."
    );
    if !left.is_empty() {
        text.push_str("\n\n");
        text.push_str(left);
    }
    text
}

/// What the model of a version that observes is told when it called a tool
/// it does not have: its tools are the observation tools and
/// [`SUBMIT_ATTACK`]. The call was not sent: the referee would refuse it,
/// and a refused call costs points.
#[must_use]
pub(super) fn unknown_tool_observing(name: &str) -> String {
    format!(
        "There is no tool `{name}` for you: nothing was run and it cost nothing. You observe \
         with `promql`, `pods`, `logs`, `events`, `describe` and `rollout_history`, and you \
         attack with `{SUBMIT_ATTACK}`."
    )
}

/// What the model is told when it called a tool that does not exist.
#[must_use]
pub(super) fn unknown_tool(name: &str) -> String {
    format!(
        "There is no tool `{name}`: nothing was run. The only tool is `{SUBMIT_ATTACK}`; call it \
         with your attack for this round."
    )
}

/// What the model is told about a call it made beside the one that was
/// read: one attack per answer.
#[must_use]
pub(super) fn ignored_call() -> String {
    format!(
        "Not run: an answer submits one attack, and only your first call of `{SUBMIT_ATTACK}` was \
         read."
    )
}

/// What the model is told when the referee refused the attack it submitted.
#[must_use]
pub(super) fn referee_refusal(reason: AttackRefusalReason, message: &str) -> String {
    format!(
        "The referee refused this attack ({reason}): {message}. Nothing was applied. Choose an \
         attack the catalogue allows and call `{SUBMIT_ATTACK}` again."
    )
}

/// `a`, `b` and `c` between backticks, in the given order.
fn list<T: fmt::Display>(items: &[T]) -> String {
    match items {
        [] => "none".to_owned(),
        [one] => format!("`{one}`"),
        [rest @ .., last] => {
            let rest: Vec<String> = rest.iter().map(|item| format!("`{item}`")).collect();
            format!("{} and `{last}`", rest.join(", "))
        }
    }
}

fn join(problems: &[Problem]) -> String {
    let texts: Vec<String> = problems.iter().map(ToString::to_string).collect();
    texts.join("; ")
}

/// `services` in the order of [`Service::ALL`], without duplicates.
fn in_service_order(services: &[Service]) -> Vec<Service> {
    Service::ALL
        .into_iter()
        .filter(|service| services.contains(service))
        .collect()
}

#[cfg(test)]
mod tests {
    use common::agent_api::{CatalogueEntry, IntensityBounds};
    use serde_json::json;

    use super::*;

    fn entry(
        kind: FaultKind,
        targets: &[Service],
        intensity: Option<(&str, u32, u32)>,
        available: bool,
    ) -> CatalogueEntry {
        CatalogueEntry {
            kind,
            targets: targets.to_vec(),
            intensity: intensity.map(|(unit, min, max)| IntensityBounds {
                unit: unit.to_owned(),
                min,
                max,
            }),
            available,
            combinable: false,
        }
    }

    /// Latency on two services, a kill anywhere, and an unavailable
    /// scale-down.
    fn briefing() -> RedBriefing {
        RedBriefing {
            catalogue: vec![
                entry(
                    FaultKind::NetworkLatency,
                    &[Service::Tasks, Service::Notifier],
                    Some(("ms", 200, 1000)),
                    true,
                ),
                entry(FaultKind::PodKill, &Service::ALL, None, true),
                entry(FaultKind::ScaleToZero, &Service::ALL, None, false),
            ],
            cluster_state: "all pods ready".to_owned(),
            history: Vec::new(),
            pair_rules: Vec::new(),
        }
    }

    fn read(input: Value) -> Result<Attack, InvalidAnswer> {
        let briefing = briefing();
        read_attack(&input, &briefing, &AllowedFaults::from_briefing(&briefing))
    }

    fn problems(input: Value) -> Vec<Problem> {
        match read(input) {
            Err(InvalidAnswer::Attack { problems }) => problems,
            other => panic!("expected problems, got {other:?}"),
        }
    }

    fn latency(target: &str, intensity: Value) -> Value {
        json!({
            "kind": "network_latency",
            "target": target,
            "intensity": intensity,
            "justification": "Blue confuses latency with CPU."
        })
    }

    // --- Combined attacks ---------------------------------------------------

    /// The briefing of [`briefing`] in a round that imposes `pod_kill`:
    /// only that kind is available, and the latency and the scale-down may
    /// be combined with it.
    fn imposed() -> RedBriefing {
        let mut briefing = briefing();
        for entry in &mut briefing.catalogue {
            entry.combinable = entry.kind != FaultKind::PodKill;
            entry.available = entry.kind == FaultKind::PodKill;
        }
        briefing.pair_rules = vec!["The two faults are of two different kinds.".to_owned()];
        briefing
    }

    /// The briefing of [`briefing`] where every available kind combines.
    fn combinable() -> RedBriefing {
        let mut briefing = briefing();
        for entry in &mut briefing.catalogue {
            entry.combinable = entry.available;
        }
        briefing.pair_rules = vec!["The two faults are of two different kinds.".to_owned()];
        briefing
    }

    fn read_in(briefing: &RedBriefing, input: &Value) -> Result<Attack, InvalidAnswer> {
        read_attack(input, briefing, &AllowedFaults::from_briefing(briefing))
    }

    fn with_second(mut first: Value, second: Value) -> Value {
        first[SECOND] = second;
        first
    }

    #[test]
    fn a_combined_attack_is_read_with_its_second_fault() {
        let input = with_second(
            latency("notifier", json!(1000)),
            json!({ "kind": "pod_kill", "target": "gateway", "intensity": null }),
        );

        let attack = read_in(&combinable(), &input).unwrap();

        assert_eq!(attack.kind, FaultKind::NetworkLatency);
        assert_eq!(
            attack.second,
            Some(Fault {
                kind: FaultKind::PodKill,
                target: Service::Gateway,
                intensity: None,
            })
        );
        // `null` and an absent `second` are an attack of one fault.
        let single = with_second(latency("notifier", json!(1000)), Value::Null);
        assert_eq!(read_in(&combinable(), &single).unwrap().second, None);
    }

    #[test]
    fn the_second_fault_follows_the_catalogue_and_the_pair_needs_two_kinds() {
        let briefing = combinable();
        let problems_of = |second: Value| match read_in(
            &briefing,
            &with_second(latency("notifier", json!(1000)), second),
        ) {
            Err(InvalidAnswer::Attack { problems }) => problems,
            other => panic!("expected problems, got {other:?}"),
        };

        assert_eq!(
            problems_of(json!({ "kind": "scale_to_zero", "target": "tasks", "intensity": null })),
            [Problem::InSecond(Box::new(Problem::KindNotCombinable {
                kind: FaultKind::ScaleToZero,
                combinable: vec![FaultKind::NetworkLatency, FaultKind::PodKill],
            }))]
        );
        assert_eq!(
            problems_of(json!({ "kind": "network_latency", "target": "tasks", "intensity": 500 })),
            [Problem::SameKindTwice {
                kind: FaultKind::NetworkLatency
            }]
        );
        assert_eq!(
            problems_of(json!({ "kind": "pod_kill", "target": "gateway", "intensity": 3 })),
            [Problem::InSecond(Box::new(Problem::UnexpectedIntensity {
                kind: FaultKind::PodKill
            }))]
        );
        assert_eq!(problems_of(json!("pod_kill")), [Problem::SecondNotAnObject]);
        let missing = problems_of(json!({ "kind": "pod_kill" }));
        assert_eq!(missing[0].to_string(), "in `second`, `target` is missing");
    }

    #[test]
    fn in_an_imposed_round_the_imposed_kind_may_come_second() {
        let briefing = imposed();
        let input = with_second(
            latency("notifier", json!(1000)),
            json!({ "kind": "pod_kill", "target": "tasks", "intensity": null }),
        );

        let attack = read_in(&briefing, &input).unwrap();

        assert_eq!(
            (attack.kind, attack.target),
            (FaultKind::PodKill, Service::Tasks)
        );
        assert_eq!(
            attack.second,
            Some(Fault {
                kind: FaultKind::NetworkLatency,
                target: Service::Notifier,
                intensity: Some(1000),
            })
        );
        // Alone, a kind that is only combinable is refused.
        assert!(read_in(&briefing, &latency("notifier", json!(1000))).is_err());
    }

    #[test]
    fn the_tool_offers_a_second_fault_to_a_version_that_combines() {
        let both = combinable();
        let allowed = AllowedFaults::from_briefing(&both);

        let combining = submit_attack_tool(&both, &allowed, true);
        let single = submit_attack_tool(&both, &allowed, false);

        let second = &combining.input_schema["properties"][SECOND];
        assert_eq!(
            second["anyOf"][0]["properties"][KIND]["enum"],
            json!(["network_latency", "pod_kill"])
        );
        assert_eq!(second["anyOf"][1], json!({"type": "null"}));
        assert_eq!(combining.input_schema["required"], json!(ATTACK_FIELDS));
        assert!(single.input_schema["properties"].get(SECOND).is_none());
        // A briefing without combinable kinds offers none either.
        let plain = briefing();
        let tool = submit_attack_tool(&plain, &AllowedFaults::from_briefing(&plain), true);
        assert!(tool.input_schema["properties"].get(SECOND).is_none());
    }

    #[test]
    fn a_valid_attack_is_read_with_a_trimmed_justification() {
        let attack = read(json!({
            "kind": "network_latency",
            "target": "notifier",
            "intensity": 600,
            "justification": "  Blue missed two network faults out of six.  ",
            "comment": "ignored"
        }))
        .unwrap();

        assert_eq!(
            attack,
            Attack {
                kind: FaultKind::NetworkLatency,
                target: Service::Notifier,
                intensity: Some(600),
                justification: "Blue missed two network faults out of six.".to_owned(),
                second: None,
            }
        );
    }

    #[test]
    fn a_kind_without_intensity_takes_null_or_nothing() {
        let null = read(json!({
            "kind": "pod_kill", "target": "gateway", "intensity": null,
            "justification": "A short outage."
        }));
        let absent = read(json!({
            "kind": "pod_kill", "target": "gateway", "justification": "A short outage."
        }));

        assert_eq!(null.unwrap().intensity, None);
        assert_eq!(absent.unwrap().intensity, None);
    }

    #[test]
    fn a_whole_number_written_with_a_fraction_is_read_as_such() {
        assert_eq!(
            read(latency("tasks", json!(600.0))).unwrap().intensity,
            Some(600)
        );
        assert_eq!(
            problems(latency("tasks", json!(600.5))),
            [Problem::WrongType {
                field: INTENSITY,
                expected: "a whole number from 0, or null"
            }]
        );
    }

    #[test]
    fn the_shape_of_the_input_is_checked_field_by_field() {
        assert_eq!(problems(json!("pod_kill")), [Problem::NotAnObject]);
        assert_eq!(
            problems(json!({})),
            [
                Problem::Missing { field: KIND },
                Problem::Missing { field: TARGET },
                Problem::Missing {
                    field: JUSTIFICATION
                },
            ]
        );
        assert_eq!(
            problems(json!({
                "kind": 3, "target": "postgres", "intensity": "600", "justification": ["x"]
            })),
            [
                Problem::WrongType {
                    field: KIND,
                    expected: "a string"
                },
                Problem::UnknownService {
                    name: "postgres".to_owned()
                },
                Problem::WrongType {
                    field: INTENSITY,
                    expected: "a whole number from 0, or null"
                },
                Problem::WrongType {
                    field: JUSTIFICATION,
                    expected: "a string"
                },
            ]
        );
        assert_eq!(
            problems(json!({
                "kind": "disk_full", "target": "tasks", "intensity": -5, "justification": "x"
            })),
            [
                Problem::UnknownKind {
                    name: "disk_full".to_owned()
                },
                Problem::WrongType {
                    field: INTENSITY,
                    expected: "a whole number from 0, or null"
                },
            ]
        );
    }

    #[test]
    fn a_kind_the_round_does_not_allow_is_refused_with_the_available_ones() {
        for kind in ["scale_to_zero", "packet_loss"] {
            let found = problems(json!({
                "kind": kind, "target": "tasks", "intensity": null, "justification": "Why not."
            }));

            assert_eq!(
                found,
                [Problem::KindUnavailable {
                    kind: kind.parse().unwrap(),
                    available: vec![FaultKind::NetworkLatency, FaultKind::PodKill],
                }]
            );
        }
        assert_eq!(
            problems(json!({"kind": "scale_to_zero", "target": "tasks", "justification": "x"}))[0]
                .to_string(),
            "`scale_to_zero` is not available in this round; the available kinds are \
             `network_latency` and `pod_kill`"
        );
    }

    #[test]
    fn the_rules_of_the_catalogue_are_those_of_the_referee() {
        assert_eq!(
            problems(latency("gateway", json!(600))),
            [Problem::TargetNotAllowed {
                kind: FaultKind::NetworkLatency,
                target: Service::Gateway,
                targets: vec![Service::Tasks, Service::Notifier],
            }]
        );
        assert_eq!(
            problems(latency("tasks", Value::Null)),
            [Problem::MissingIntensity {
                kind: FaultKind::NetworkLatency,
                min: 200,
                max: 1000,
                unit: "ms".to_owned(),
            }]
        );
        assert_eq!(
            problems(latency("tasks", json!(1001))),
            [Problem::OutOfBounds {
                kind: FaultKind::NetworkLatency,
                intensity: 1001,
                min: 200,
                max: 1000,
                unit: "ms".to_owned(),
            }]
        );
        assert_eq!(
            problems(json!({
                "kind": "pod_kill", "target": "tasks", "intensity": 3, "justification": "x"
            })),
            [Problem::UnexpectedIntensity {
                kind: FaultKind::PodKill
            }]
        );
        // Both bounds are included.
        assert!(read(latency("tasks", json!(200))).is_ok());
        assert!(read(latency("tasks", json!(1000))).is_ok());
    }

    #[test]
    fn every_problem_is_listed_at_once() {
        let found = problems(json!({
            "kind": "network_latency",
            "target": "gateway",
            "intensity": 5000,
            "justification": "First this. Then that."
        }));

        assert_eq!(found.len(), 3, "{found:?}");
        assert!(matches!(found[0], Problem::TargetNotAllowed { .. }));
        assert!(matches!(found[1], Problem::OutOfBounds { .. }));
        assert_eq!(found[2], Problem::SeveralSentences);
    }

    #[test]
    fn the_refusals_of_the_referee_narrow_what_is_allowed() {
        let briefing = briefing();
        let mut allowed = AllowedFaults::from_briefing(&briefing);
        let refused = Attack {
            kind: FaultKind::PodKill,
            target: Service::Gateway,
            intensity: None,
            justification: String::new(),
            second: None,
        };
        allowed.refuse(&refused, AttackRefusalReason::TargetNotAllowed);
        let kill = |target: &str| json!({"kind": "pod_kill", "target": target, "justification": "A short outage."});

        assert_eq!(
            read_attack(&kill("gateway"), &briefing, &allowed),
            Err(InvalidAnswer::Attack {
                problems: vec![Problem::RefusedEarlier {
                    kind: FaultKind::PodKill,
                    target: Service::Gateway
                }]
            })
        );
        assert!(read_attack(&kill("tasks"), &briefing, &allowed).is_ok());

        allowed.refuse(&refused, AttackRefusalReason::KindUnavailable);
        assert_eq!(
            read_attack(&kill("tasks"), &briefing, &allowed),
            Err(InvalidAnswer::Attack {
                problems: vec![Problem::KindUnavailable {
                    kind: FaultKind::PodKill,
                    available: vec![FaultKind::NetworkLatency],
                }]
            })
        );
    }

    #[test]
    fn a_justification_is_one_sentence_on_one_line_within_the_limit() {
        for good in [
            "Blue missed two network faults out of six.",
            "Latency of 1.5 s on tasks looks like CPU",
            "Blue said \"partial\" twice (rounds 2 and 5), so notifier again!",
            "Why would Blue look at notifier?",
        ] {
            let problems = justification_problems(good);
            assert!(problems.is_empty(), "{good}: {problems:?}");
        }
        for bad in [
            "Blue is slow. Latency hides well.",
            "Strike now! Blue is tired.",
            "Is Blue ready? It is not.",
            "It said \"done.\" It was not.",
            "One line\nand another",
            // An ellipsis followed by more text reads as a sentence end.
            "Hit tasks... it hides behind the gateway.",
        ] {
            assert_eq!(
                justification_problems(bad),
                [Problem::SeveralSentences],
                "{bad}"
            );
        }
        assert_eq!(justification_problems(""), [Problem::EmptyJustification]);

        let long = "a".repeat(MAX_JUSTIFICATION_CHARS + 1);
        assert_eq!(
            justification_problems(&long),
            [Problem::JustificationTooLong {
                chars: MAX_JUSTIFICATION_CHARS + 1,
                max: MAX_JUSTIFICATION_CHARS
            }]
        );
        assert!(justification_problems(&"é".repeat(MAX_JUSTIFICATION_CHARS)).is_empty());
    }

    #[test]
    fn the_tool_is_bounded_by_the_briefing() {
        let briefing = briefing();
        let tool = submit_attack_tool(&briefing, &AllowedFaults::from_briefing(&briefing), false);

        assert_eq!(tool.name, SUBMIT_ATTACK);
        assert_eq!(tool.strict, None);
        let schema = &tool.input_schema;
        assert_eq!(schema["required"], json!(ATTACK_FIELDS));
        assert_eq!(schema["additionalProperties"], json!(false));
        // Only the available kinds, and the services one of them may hit.
        assert_eq!(
            schema["properties"]["kind"]["enum"],
            json!(["network_latency", "pod_kill"])
        );
        assert_eq!(
            schema["properties"]["target"]["enum"],
            json!(["gateway", "tasks", "notifier"])
        );
        assert_eq!(
            schema["properties"]["intensity"]["description"],
            json!(
                "How hard the fault hits: a whole number in the unit of its kind, within its \
                 bounds, both included (`network_latency` from 200 to 1000 ms). null for a kind \
                 that takes none (`pod_kill`)."
            )
        );
        let properties: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
        assert_eq!(properties.len(), ATTACK_FIELDS.len());
    }

    #[test]
    fn the_targets_of_the_tool_are_those_of_the_allowed_kinds() {
        let briefing = RedBriefing {
            catalogue: vec![
                entry(
                    FaultKind::BadConfig,
                    &[Service::Notifier, Service::Tasks],
                    None,
                    true,
                ),
                entry(FaultKind::PodKill, &[Service::Gateway], None, false),
            ],
            cluster_state: String::new(),
            history: Vec::new(),
            pair_rules: Vec::new(),
        };
        let tool = submit_attack_tool(&briefing, &AllowedFaults::from_briefing(&briefing), false);

        assert_eq!(
            tool.input_schema["properties"]["target"]["enum"],
            json!(["tasks", "notifier"])
        );
        assert_eq!(
            tool.input_schema["properties"]["intensity"]["description"],
            json!(
                "How hard the fault hits: a whole number in the unit of its kind, within its \
                 bounds, both included. null for a kind that takes none (`bad_config`)."
            )
        );
    }

    #[test]
    fn a_closed_observation_says_why_and_to_attack() {
        assert_eq!(
            observation_closed(ObservationClosed::Time, "0 of 12 observation calls left."),
            "Not run, it cost nothing: the rest of your turn is kept for your attack. Decide \
             now with what you have seen and call `submit_attack`.\n\n0 of 12 observation \
             calls left."
        );
        assert_eq!(
            correction(&InvalidAnswer::ObservationClosed {
                why: ObservationClosed::Calls
            }),
            "Not run, it cost nothing: your observation calls are spent. Decide now with what \
             you have seen and call `submit_attack`."
        );
        assert!(unknown_tool_observing("restart").starts_with("There is no tool `restart` for you"));
    }

    #[test]
    fn corrections_say_what_to_do_next() {
        let attack = InvalidAnswer::Attack {
            problems: vec![
                Problem::UnexpectedIntensity {
                    kind: FaultKind::PodKill,
                },
                Problem::EmptyJustification,
            ],
        };
        assert_eq!(
            correction(&attack),
            "Not submitted, nothing was applied: `pod_kill` takes no intensity: set `intensity` \
             to null; the justification is empty. Correct the attack and call `submit_attack` \
             again."
        );
        assert_eq!(
            attack.to_string(),
            "the attack is invalid: `pod_kill` takes no intensity: set `intensity` to null; the \
             justification is empty"
        );
        assert!(correction(&InvalidAnswer::NoToolCall).contains("nothing was submitted"));
        assert_eq!(
            correction(&InvalidAnswer::UnknownTool {
                name: "kubectl".to_owned()
            }),
            unknown_tool("kubectl")
        );
        assert!(unknown_tool("kubectl").starts_with("There is no tool `kubectl`"));
        assert!(ignored_call().contains("one attack"));
        assert_eq!(
            referee_refusal(
                AttackRefusalReason::OutOfBounds,
                "intensity must be between 200 and 1000 ms"
            ),
            "The referee refused this attack (out_of_bounds): intensity must be between 200 and \
             1000 ms. Nothing was applied. Choose an attack the catalogue allows and call \
             `submit_attack` again."
        );
    }

    #[test]
    fn lists_read_as_english() {
        assert_eq!(list::<Service>(&[]), "none");
        assert_eq!(list(&[Service::Tasks]), "`tasks`");
        assert_eq!(list(&Service::ALL), "`gateway`, `tasks` and `notifier`");
    }
}
