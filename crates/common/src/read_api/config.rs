//! The configuration of a tournament.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::wire::wire_names;
use crate::{FaultKind, Side};

/// How an AI player reaches its model.
///
/// In JSON: `"api_credits"`, `"claude_code_session"` or `"local_ollama"`.
/// These are the three option cards of the New match screen.
///
/// Which connections the referee can actually serve, and which models each
/// one offers, is told by the [`ModelCatalogue`](super::ModelCatalogue).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    /// The Claude API with a Console key, paid with the monthly API credits
    /// of the plan. The default, and the only connection whose calls count
    /// against the [`CreditBudget`](super::CreditBudget).
    #[default]
    ApiCredits,
    /// A `claude -p` session logged in with the account of the plan: every
    /// call uses the limits of the plan instead of credits.
    ClaudeCodeSession,
    /// A model served by a local Ollama. No account, no credits.
    LocalOllama,
}

wire_names!(Connection as "connection" {
    ApiCredits => "api_credits",
    ClaudeCodeSession => "claude_code_session",
    LocalOllama => "local_ollama",
});

/// A side played by a model.
///
/// ```json
/// { "model": "claude-opus-5-5", "connection": "api_credits" }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AiPlayer {
    /// Identifier of the model: the `id` of a
    /// [`ModelInfo`](super::ModelInfo) of the catalogue, e.g.
    /// `"claude-opus-5-5"`. The agent of the side reads it from here.
    pub model: String,
    /// How the model is reached. `"api_credits"` when left out.
    #[serde(default)]
    pub connection: Connection,
}

impl AiPlayer {
    /// A player on the default connection, the API credits.
    #[must_use]
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            connection: Connection::default(),
        }
    }
}

/// Who plays Red: a model, or the random baseline.
///
/// In JSON it is an object tagged by `kind`. The runbook baseline is not a
/// value of this type: it only exists for Blue.
///
/// ```json
/// { "kind": "ai", "model": "claude-sonnet-5-5", "connection": "api_credits" }
/// ```
///
/// ```json
/// { "kind": "random", "seed": 42 }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RedPlayer {
    /// A model chooses the fault that should hurt most and justifies it.
    Ai(AiPlayer),
    /// The baseline: an allowed fault drawn at random.
    Random {
        /// Seed of the draw; the same seed gives the same attacks. `null`
        /// (or left out) asks the referee to draw one. The configuration the
        /// API returns always carries the seed that is used, so a run can be
        /// reproduced.
        seed: Option<u32>,
    },
}

impl RedPlayer {
    /// The model player, or `None` for the baseline.
    #[must_use]
    pub const fn ai(&self) -> Option<&AiPlayer> {
        match self {
            Self::Ai(player) => Some(player),
            Self::Random { .. } => None,
        }
    }
}

/// Who plays Blue: a model, or the runbook baseline.
///
/// In JSON it is an object tagged by `kind`. The random baseline is not a
/// value of this type: it only exists for Red.
///
/// ```json
/// { "kind": "ai", "model": "claude-opus-5-5", "connection": "api_credits" }
/// ```
///
/// ```json
/// { "kind": "runbook" }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BluePlayer {
    /// The on-call agent under evaluation: a model that investigates with
    /// tool calls and declares a diagnosis.
    Ai(AiPlayer),
    /// The baseline: a script with fixed rules, without a model.
    Runbook,
}

impl BluePlayer {
    /// The model player, or `None` for the baseline.
    #[must_use]
    pub const fn ai(&self) -> Option<&AiPlayer> {
        match self {
            Self::Ai(player) => Some(player),
            Self::Runbook => None,
        }
    }
}

/// What Blue may spend in one round.
///
/// ```json
/// { "tool_calls": 30, "actions": 4 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct BlueBudget {
    /// Tool calls per round. 30 when left out.
    pub tool_calls: u32,
    /// Actions (tool calls that change the cluster) per round. 4 when left
    /// out.
    pub actions: u32,
}

impl BlueBudget {
    /// Default of [`BlueBudget::tool_calls`].
    pub const DEFAULT_TOOL_CALLS: u32 = 30;
    /// Default of [`BlueBudget::actions`].
    pub const DEFAULT_ACTIONS: u32 = 4;
}

impl Default for BlueBudget {
    fn default() -> Self {
        Self {
            tool_calls: Self::DEFAULT_TOOL_CALLS,
            actions: Self::DEFAULT_ACTIONS,
        }
    }
}

/// How hard each side may go: the rules of play a tournament picks, beside
/// Blue's budget and the kinds of fault.
///
/// ```json
/// { "preset": "max", "max_faults": 2, "intensity": "full", "referee_repairs": false, "relaxed_pairs": true }
/// ```
///
/// Whatever the rules, the safety floor of the referee stays: faults only
/// ever target the demo application's namespace, every round has a deadline
/// and every fault is removed when its round ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct Rules {
    /// The preset the rules were picked from, for people. `standard` when
    /// left out. The other fields are the rules; the preset only names them.
    pub preset: RulesPreset,
    /// How many faults one attack may combine: 1 or 2. 2 when left out.
    pub max_faults: u8,
    /// How strong a fault may be. `full` when left out.
    pub intensity: IntensityLevel,
    /// Whether a correct diagnosis makes the referee lift the fault it names.
    /// `true` when left out. When `false`, Blue has to repair the service with
    /// its own actions after naming the fault, and the faults stay in place
    /// until the round ends; the referee removes them then.
    pub referee_repairs: bool,
    /// Whether the balance rules of a combined attack are lifted: two faults
    /// that both patch a deployment (on two services), and the same kind
    /// twice in a row. The rules that keep a fault from hiding or ending the
    /// other stay. `false` when left out.
    pub relaxed_pairs: bool,
}

impl Rules {
    /// Smallest [`Rules::max_faults`].
    pub const MIN_FAULTS: u8 = 1;
    /// Largest [`Rules::max_faults`]: an attack holds two faults at most.
    pub const MAX_FAULTS: u8 = 2;

    /// The rules of a preset. `custom` gives the standard rules, to be
    /// changed field by field.
    #[must_use]
    pub const fn of(preset: RulesPreset) -> Self {
        match preset {
            RulesPreset::Max => Self {
                preset,
                max_faults: Self::MAX_FAULTS,
                intensity: IntensityLevel::Full,
                referee_repairs: false,
                relaxed_pairs: true,
            },
            RulesPreset::Restricted => Self {
                preset,
                max_faults: 1,
                intensity: IntensityLevel::Gentle,
                referee_repairs: true,
                relaxed_pairs: false,
            },
            RulesPreset::Standard | RulesPreset::Custom => Self {
                preset,
                max_faults: Self::MAX_FAULTS,
                intensity: IntensityLevel::Full,
                referee_repairs: true,
                relaxed_pairs: false,
            },
        }
    }

    /// Whether an attack may combine two faults.
    #[must_use]
    pub const fn allows_combined(&self) -> bool {
        self.max_faults >= 2
    }
}

impl Default for Rules {
    fn default() -> Self {
        Self::of(RulesPreset::Standard)
    }
}

/// The named sets of [`Rules`] of the New match screen.
///
/// In JSON: `"max"`, `"standard"`, `"restricted"` or `"custom"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RulesPreset {
    /// Both sides at full strength: two faults at once, the balance rules
    /// lifted, and Blue repairs by itself.
    Max,
    /// The rules of the game before presets existed.
    #[default]
    Standard,
    /// One gentle fault per round, lifted by a correct diagnosis.
    Restricted,
    /// Rules changed one by one.
    Custom,
}

/// How strong a fault may be.
///
/// In JSON: `"gentle"` or `"full"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum IntensityLevel {
    /// Up to the default intensity of each kind.
    Gentle,
    /// Up to the maximum of the catalogue.
    #[default]
    Full,
}

/// The configuration of a tournament: who plays each side, and the rules.
///
/// It is the body of `POST /api/tournaments`, the content of the
/// configuration files of the tournament runner, and what the referee stores
/// and returns in a [`Tournament`](super::Tournament). The agents read their
/// model from it.
///
/// Only `red` and `blue` are required. The rules have the defaults of the
/// design, so a file can be as short as:
///
/// ```json
/// {
///   "red": { "kind": "ai", "model": "claude-sonnet-5-5" },
///   "blue": { "kind": "runbook" }
/// }
/// ```
///
/// The referee always writes every field:
///
/// ```json
/// {
///   "name": "Red AI vs Blue runbook",
///   "series": "december-eval",
///   "red": { "kind": "ai", "model": "claude-sonnet-5-5", "connection": "api_credits" },
///   "blue": { "kind": "runbook" },
///   "rounds": 20,
///   "max_round_duration_ms": 600000,
///   "blue_budget": { "tool_calls": 30, "actions": 4 },
///   "faults": [
///     "pod_kill", "network_latency", "packet_loss", "http_error",
///     "cpu_stress", "memory_stress", "bad_config", "scale_to_zero"
///   ]
/// }
/// ```
///
/// # The three matchups of the evaluation
///
/// A tournament is one matchup: one Red against one Blue. The evaluation
/// compares three of them (Red AI against Blue AI, Red AI against the
/// runbook, random Red against Blue AI), which are three configurations with
/// the same rules and the same [`series`](Self::series).
///
/// # Validation
///
/// [`TournamentConfig::problems`] checks the rules that only depend on the
/// configuration itself, and
/// [`ModelCatalogue::problems`](super::ModelCatalogue::problems) the players
/// against the models the referee offers. Everything that needs the state of
/// the referee (another tournament is running, the series is full) is the
/// referee's.
///
/// As everywhere in this crate, unknown fields are ignored on input. A
/// misspelled rule in a hand-written file is therefore not an error: the rule
/// keeps its default, and the configuration the API returns shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TournamentConfig {
    /// A label for people, e.g. `"Red AI vs Blue runbook"`. `null` when the
    /// tournament has none.
    pub name: Option<String>,
    /// The comparison this tournament belongs to. The tournaments that share
    /// a series are the matchups the Results screen shows side by side.
    /// `null` for a tournament that stands alone.
    pub series: Option<String>,
    /// Who attacks.
    pub red: RedPlayer,
    /// Who defends.
    pub blue: BluePlayer,
    /// Number of rounds, from [`MIN_ROUNDS`](Self::MIN_ROUNDS) to
    /// [`MAX_ROUNDS`](Self::MAX_ROUNDS). 20 when left out. The New match
    /// screen offers 5, 10 and 20.
    #[serde(default = "default_rounds")]
    pub rounds: u32,
    /// The longest a round may last, from the moment it is opened, in
    /// milliseconds. Ten minutes when left out. How the referee splits it
    /// between the phases of a round is its own rule.
    #[serde(default = "default_max_round_duration_ms")]
    pub max_round_duration_ms: u64,
    /// What Blue may spend in one round.
    #[serde(default)]
    pub blue_budget: BlueBudget,
    /// The kinds of fault Red may inject, in the order of [`FaultKind`]. All
    /// eight when left out; never empty. A kind listed twice counts once.
    #[serde(default = "all_faults")]
    pub faults: BTreeSet<FaultKind>,
    /// Whether the two models swap sides every round, to compare them head
    /// to head: [`red`](Self::red)'s model attacks and
    /// [`blue`](Self::blue)'s defends in the odd rounds, and the reverse in
    /// the even rounds. Both players must be models and `rounds` even.
    /// `false` when left out.
    ///
    /// So that both orders face the same faults, each pair of rounds (1 and
    /// 2, 3 and 4, ...) is played with one kind of fault, the same for both
    /// attackers: the kinds of [`faults`](Self::faults) in turn, in their
    /// order ([`TournamentConfig::pair_fault`]).
    #[serde(default)]
    pub alternate_roles: bool,
    /// How hard each side may go. The standard rules when left out.
    #[serde(default)]
    pub rules: Rules,
    /// The preventive defences of the demo app, set up by the referee at the
    /// start of each round. None when left out.
    #[serde(default, skip_serializing_if = "Defences::is_none")]
    #[cfg_attr(test, ts(as = "Option<Defences>", optional))]
    pub defences: Defences,
}

/// The preventive defences of the demo app: countermeasures put in place
/// before Red attacks, so that some faults do no harm. The referee switches
/// them on at the start of each round, and the sync of the round's end puts
/// the app back to Git, where they are off.
///
/// | Defence | What it does | Parries |
/// |---|---|---|
/// | `spare_copies` | a spare copy of `gateway` and of `tasks`, out of reach of the faults of the main copy; the gateway calls each copy of `tasks` and sets a failing one aside | every fault on `tasks`; `pod_kill` and `scale_to_zero` on `gateway` |
/// | `notify_queue` | `tasks` answers once the task is stored and sends the notification afterwards, with retries | every fault on `notifier` |
/// | `config_guard` | each service replaces an absurd timing setting by its safe default | `bad_config` |
///
/// Nothing parries `network_latency`, `packet_loss`, `http_error` or
/// `cpu_stress` on `gateway`: the front door has no copy in front of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct Defences {
    /// Spare copies of `gateway` and `tasks`, and calls to each copy.
    pub spare_copies: bool,
    /// Notifications sent after the answer, with retries.
    pub notify_queue: bool,
    /// Absurd timing settings replaced by safe defaults.
    pub config_guard: bool,
}

impl Defences {
    /// Every defence.
    pub const ALL: Self = Self {
        spare_copies: true,
        notify_queue: true,
        config_guard: true,
    };

    /// Whether no defence is on.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// How many defences are on.
    #[must_use]
    pub fn count(&self) -> usize {
        [self.spare_copies, self.notify_queue, self.config_guard]
            .into_iter()
            .filter(|on| *on)
            .count()
    }

    /// What Blue is told about the defences in place, in the brief of a round;
    /// `None` when there is none.
    #[must_use]
    pub fn blue_brief(self) -> Option<String> {
        let defences = self;
        if defences.is_none() {
            return None;
        }
        let mut lines = vec!["Preventive defences are in place in the demo app:".to_owned()];
        if defences.spare_copies {
            lines.push(
                "- spare copies: deployments `gateway-spare` and `tasks-spare` (1 replica each) \
                 serve next to the main copies and are out of reach of Red's faults; the gateway \
                 calls each copy of tasks directly and sets a failing one aside for 10 s."
                    .to_owned(),
            );
        }
        if defences.notify_queue {
            lines.push(
                "- notification queue: tasks answers once a task is stored and sends the \
                 notification afterwards, with retries, so a notifier fault no longer fails creates."
                    .to_owned(),
            );
        }
        if defences.config_guard {
            lines.push(
                "- config guard: each service replaces an absurd timing setting (a timeout under \
                 100 ms, a delay over 1 s) by its safe default."
                    .to_owned(),
            );
        }
        lines.push(
            "A fault these defences absorb leaves the SLOs green: if they stay green after the \
             attack, the round ends as parried and you win it. You may still name the fault."
                .to_owned(),
        );
        Some(lines.join("\n"))
    }

    /// Whether these defences keep `fault` on `target` from doing harm.
    #[must_use]
    pub fn parries(&self, fault: FaultKind, target: crate::Service) -> bool {
        use crate::Service;
        match target {
            Service::Notifier if self.notify_queue => true,
            Service::Tasks if self.spare_copies => true,
            Service::Gateway
                if self.spare_copies
                    && matches!(fault, FaultKind::PodKill | FaultKind::ScaleToZero) =>
            {
                true
            }
            _ => self.config_guard && fault == FaultKind::BadConfig,
        }
    }
}

/// Who played each side of one round: the players of the configuration, or
/// the two models the other way round in the even rounds of a tournament
/// that [alternates roles](TournamentConfig::alternate_roles).
///
/// ```json
/// {
///   "red": { "kind": "ai", "model": "claude-opus-5-5", "connection": "api_credits" },
///   "blue": { "kind": "ai", "model": "claude-sonnet-5-5", "connection": "api_credits" }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RoundPlayers {
    /// Who attacked.
    pub red: RedPlayer,
    /// Who defended.
    pub blue: BluePlayer,
}

impl RoundPlayers {
    /// The model player of `side`, or `None` for a baseline.
    #[must_use]
    pub const fn ai(&self, side: Side) -> Option<&AiPlayer> {
        match side {
            Side::Red => self.red.ai(),
            Side::Blue => self.blue.ai(),
        }
    }
}

fn default_rounds() -> u32 {
    TournamentConfig::DEFAULT_ROUNDS
}

fn default_max_round_duration_ms() -> u64 {
    TournamentConfig::DEFAULT_MAX_ROUND_DURATION_MS
}

fn all_faults() -> BTreeSet<FaultKind> {
    FaultKind::ALL.into_iter().collect()
}

impl TournamentConfig {
    /// The shortest tournament: one round.
    pub const MIN_ROUNDS: u32 = 1;
    /// The longest tournament: the largest choice of the New match screen,
    /// and the number of cells of the rounds strip of the Live screen. The
    /// responses that list the rounds of a tournament are sized with it and
    /// are not paginated.
    pub const MAX_ROUNDS: u32 = 20;
    /// Default of [`rounds`](Self::rounds).
    pub const DEFAULT_ROUNDS: u32 = 20;
    /// Default of [`max_round_duration_ms`](Self::max_round_duration_ms): ten
    /// minutes.
    pub const DEFAULT_MAX_ROUND_DURATION_MS: u64 = 10 * 60 * 1000;
    /// Red's model in [`TournamentConfig::default`].
    pub const DEFAULT_RED_MODEL: &'static str = "claude-sonnet-5-5";
    /// Blue's model in [`TournamentConfig::default`].
    pub const DEFAULT_BLUE_MODEL: &'static str = "claude-opus-5-5";
    /// The longest [`name`](Self::name) or [`series`](Self::series), in
    /// characters.
    pub const MAX_LABEL_CHARS: usize = 64;
    /// The most tournaments one [`series`](Self::series) can hold. It bounds
    /// the [`TournamentResults`](super::TournamentResults), which carry every
    /// matchup of a series. The referee enforces it when a tournament is
    /// created.
    pub const MAX_SERIES_TOURNAMENTS: usize = 8;

    /// A configuration with these players and the default rules.
    #[must_use]
    pub fn new(red: RedPlayer, blue: BluePlayer) -> Self {
        Self {
            name: None,
            series: None,
            red,
            blue,
            rounds: Self::DEFAULT_ROUNDS,
            max_round_duration_ms: Self::DEFAULT_MAX_ROUND_DURATION_MS,
            blue_budget: BlueBudget::default(),
            faults: all_faults(),
            alternate_roles: false,
            rules: Rules::default(),
            defences: Defences::default(),
        }
    }

    /// Who plays each side in round `number` (from 1): the players of the
    /// configuration, or, in an even round of a tournament that
    /// [alternates roles](Self::alternate_roles), the model of `blue`
    /// attacking and the model of `red` defending.
    #[must_use]
    pub fn players_in_round(&self, number: u32) -> RoundPlayers {
        if self.swaps_in_round(number) {
            if let (RedPlayer::Ai(red), BluePlayer::Ai(blue)) = (&self.red, &self.blue) {
                return RoundPlayers {
                    red: RedPlayer::Ai(blue.clone()),
                    blue: BluePlayer::Ai(red.clone()),
                };
            }
        }
        RoundPlayers {
            red: self.red.clone(),
            blue: self.blue.clone(),
        }
    }

    /// Whether the models play the other way round in round `number`: an
    /// even round of a tournament that alternates roles.
    #[must_use]
    pub const fn swaps_in_round(&self, number: u32) -> bool {
        self.alternate_roles && number.is_multiple_of(2)
    }

    /// The one kind of fault Red may inject in round `number` when the
    /// tournament alternates roles; `None` otherwise, when Red chooses among
    /// [`faults`](Self::faults).
    ///
    /// The rounds go by pairs (1 and 2, 3 and 4, ...), and both rounds of a
    /// pair get the same kind, so that each model attacks and defends with
    /// the same faults: the comparison of the two orders is fair round pair
    /// by round pair. The pairs take the kinds of `faults` in turn, in their
    /// order, starting over after the last: with 20 rounds and the eight
    /// kinds, the first two kinds are played by two pairs and the others by
    /// one. Two pairs in a row never share a kind when two or more are
    /// allowed, which keeps the rule "not the same kind twice in a row"
    /// between pairs.
    #[must_use]
    pub fn pair_fault(&self, number: u32) -> Option<FaultKind> {
        if !self.alternate_roles || self.faults.is_empty() {
            return None;
        }
        let pair = usize::try_from(number.saturating_sub(1) / 2).unwrap_or(0);
        self.faults.iter().nth(pair % self.faults.len()).copied()
    }

    /// The model player of `side`, or `None` when the side is a baseline.
    #[must_use]
    pub const fn ai(&self, side: Side) -> Option<&AiPlayer> {
        match side {
            Side::Red => self.red.ai(),
            Side::Blue => self.blue.ai(),
        }
    }

    /// Every rule of the configuration that is broken, in the order of the
    /// fields; empty when the configuration is valid.
    ///
    /// | Rule | Error |
    /// | --- | --- |
    /// | `name` and `series`, when present, are not blank and hold at most 64 characters | [`ConfigError::Label`] |
    /// | the model of an AI player is not blank | [`ConfigError::BlankModel`] |
    /// | `rounds` is between 1 and 20 | [`ConfigError::Rounds`] |
    /// | `max_round_duration_ms` is not zero | [`ConfigError::RoundDuration`] |
    /// | `blue_budget.tool_calls` is not zero | [`ConfigError::ToolCalls`] |
    /// | `faults` is not empty | [`ConfigError::NoFault`] |
    /// | with `alternate_roles`, both players are models | [`ConfigError::AlternateRolesNeedModels`] |
    /// | with `alternate_roles`, `rounds` is even | [`ConfigError::AlternateRolesOddRounds`] |
    /// | `rules.max_faults` is 1 or 2 | [`ConfigError::MaxFaults`] |
    ///
    /// `blue_budget.actions` may be zero: Blue then only observes and
    /// declares.
    #[must_use]
    pub fn problems(&self) -> Vec<ConfigError> {
        let mut problems = Vec::new();

        for (field, label) in [("name", &self.name), ("series", &self.series)] {
            if let Some(label) = label {
                let chars = label.chars().count();
                if label.trim().is_empty() || chars > Self::MAX_LABEL_CHARS {
                    problems.push(ConfigError::Label { field });
                }
            }
        }
        for side in Side::ALL {
            if self.ai(side).is_some_and(|ai| ai.model.trim().is_empty()) {
                problems.push(ConfigError::BlankModel { side });
            }
        }
        if !(Self::MIN_ROUNDS..=Self::MAX_ROUNDS).contains(&self.rounds) {
            problems.push(ConfigError::Rounds {
                rounds: self.rounds,
            });
        }
        if self.max_round_duration_ms == 0 {
            problems.push(ConfigError::RoundDuration);
        }
        if self.blue_budget.tool_calls == 0 {
            problems.push(ConfigError::ToolCalls);
        }
        if self.faults.is_empty() {
            problems.push(ConfigError::NoFault);
        }
        if self.alternate_roles {
            if self.red.ai().is_none() || self.blue.ai().is_none() {
                problems.push(ConfigError::AlternateRolesNeedModels);
            }
            if !self.rounds.is_multiple_of(2) {
                problems.push(ConfigError::AlternateRolesOddRounds {
                    rounds: self.rounds,
                });
            }
        }
        if !(Rules::MIN_FAULTS..=Rules::MAX_FAULTS).contains(&self.rules.max_faults) {
            problems.push(ConfigError::MaxFaults {
                max_faults: self.rules.max_faults,
            });
        }

        problems
    }

    /// Checks the rules listed on [`TournamentConfig::problems`].
    ///
    /// # Errors
    ///
    /// The first broken rule, in the order of the fields.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.problems().into_iter().next().map_or(Ok(()), Err)
    }
}

/// The default match of the New match screen: Claude Sonnet 5.5 attacks,
/// Claude Opus 5.5 defends, both on the API credits, with the default rules.
impl Default for TournamentConfig {
    fn default() -> Self {
        Self::new(
            RedPlayer::Ai(AiPlayer::new(Self::DEFAULT_RED_MODEL)),
            BluePlayer::Ai(AiPlayer::new(Self::DEFAULT_BLUE_MODEL)),
        )
    }
}

/// A rule a [`TournamentConfig`] breaks.
///
/// The message is what the referee puts in the body of an `invalid_config`
/// error.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConfigError {
    /// `name` or `series` is blank or too long.
    #[error("{field} must not be blank and must hold at most 64 characters")]
    Label {
        /// The field: `"name"` or `"series"`.
        field: &'static str,
    },
    /// The model of an AI player is blank.
    #[error("{side}.model must not be blank")]
    BlankModel {
        /// The side of the player.
        side: Side,
    },
    /// `rounds` is outside its bounds.
    #[error("rounds must be between 1 and 20, got {rounds}")]
    Rounds {
        /// The rejected value.
        rounds: u32,
    },
    /// `max_round_duration_ms` is zero.
    #[error("max_round_duration_ms must be greater than zero")]
    RoundDuration,
    /// `blue_budget.tool_calls` is zero.
    #[error("blue_budget.tool_calls must be at least 1")]
    ToolCalls,
    /// `faults` is empty.
    #[error("faults must allow at least one kind of fault")]
    NoFault,
    /// `alternate_roles` with a baseline on a side.
    #[error("alternate_roles needs a model on both sides")]
    AlternateRolesNeedModels,
    /// `alternate_roles` with an odd number of rounds.
    #[error("alternate_roles needs an even number of rounds, got {rounds}")]
    AlternateRolesOddRounds {
        /// The rejected value.
        rounds: u32,
    },
    /// `rules.max_faults` is not 1 or 2.
    #[error("rules.max_faults must be 1 or 2, got {max_faults}")]
    MaxFaults {
        /// The rejected value.
        max_faults: u8,
    },
    /// The model of an AI player is not in the catalogue.
    #[error("{side}.model `{model}` is not a model of the catalogue")]
    UnknownModel {
        /// The side of the player.
        side: Side,
        /// The rejected model.
        model: String,
    },
    /// The model of an AI player cannot be reached through its connection.
    #[error("{side}.model `{model}` is not offered on the `{connection}` connection")]
    ModelNotOnConnection {
        /// The side of the player.
        side: Side,
        /// The model.
        model: String,
        /// The connection that does not offer it.
        connection: Connection,
    },
    /// The connection of an AI player is not set up on the referee's side.
    #[error("{side}.connection `{connection}` is not available")]
    ConnectionUnavailable {
        /// The side of the player.
        side: Side,
        /// The connection.
        connection: Connection,
    },
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::json;

    use super::{
        AiPlayer, BlueBudget, BluePlayer, ConfigError, Connection, Defences, IntensityLevel,
        RedPlayer, Rules, RulesPreset,
    };
    use crate::read_api::samples;
    use crate::read_api::TournamentConfig;
    use crate::testing::{assert_json, assert_wire_names};
    use crate::{FaultKind, Side};

    #[test]
    fn connection_wire_names() {
        assert_wire_names(
            &Connection::ALL,
            &["api_credits", "claude_code_session", "local_ollama"],
        );
        assert_eq!(Connection::default(), Connection::ApiCredits);
    }

    #[test]
    fn players_are_tagged_by_kind() {
        assert_json(
            &RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5")),
            json!({ "kind": "ai", "model": "claude-sonnet-5-5", "connection": "api_credits" }),
        );
        assert_json(
            &RedPlayer::Random { seed: Some(42) },
            json!({ "kind": "random", "seed": 42 }),
        );
        assert_json(
            &RedPlayer::Random { seed: None },
            json!({ "kind": "random", "seed": null }),
        );
        assert_json(
            &BluePlayer::Ai(AiPlayer {
                model: "llama3.3".to_owned(),
                connection: Connection::LocalOllama,
            }),
            json!({ "kind": "ai", "model": "llama3.3", "connection": "local_ollama" }),
        );
        assert_json(&BluePlayer::Runbook, json!({ "kind": "runbook" }));
    }

    #[test]
    fn a_baseline_only_exists_for_its_own_side() {
        let runbook = json!({ "kind": "runbook" });
        let random = json!({ "kind": "random", "seed": 1 });

        assert!(serde_json::from_value::<RedPlayer>(runbook).is_err());
        assert!(serde_json::from_value::<BluePlayer>(random).is_err());
    }

    #[test]
    fn an_ai_player_needs_a_model_and_a_baseline_takes_none() {
        assert!(serde_json::from_value::<RedPlayer>(json!({ "kind": "ai" })).is_err());
        assert!(serde_json::from_value::<BluePlayer>(json!({ "kind": "ai" })).is_err());
        assert!(
            serde_json::from_value::<BluePlayer>(json!({ "model": "claude-opus-5-5" })).is_err()
        );

        // Unknown fields are ignored, so a model next to a baseline is
        // dropped, not kept.
        let runbook: BluePlayer =
            serde_json::from_value(json!({ "kind": "runbook", "model": "claude-opus-5-5" }))
                .unwrap();
        assert_eq!(runbook, BluePlayer::Runbook);
        assert_eq!(runbook.ai(), None);
    }

    #[test]
    fn connection_and_seed_may_be_omitted_on_input() {
        let ai: RedPlayer =
            serde_json::from_value(json!({ "kind": "ai", "model": "claude-haiku-5-5" })).unwrap();
        let random: RedPlayer = serde_json::from_value(json!({ "kind": "random" })).unwrap();

        assert_eq!(ai, RedPlayer::Ai(AiPlayer::new("claude-haiku-5-5")));
        assert_eq!(random, RedPlayer::Random { seed: None });
    }

    #[test]
    fn blue_budget_json_and_defaults() {
        assert_json(
            &BlueBudget::default(),
            json!({ "tool_calls": 30, "actions": 4 }),
        );

        let partial: BlueBudget = serde_json::from_value(json!({ "actions": 2 })).unwrap();
        assert_eq!(
            partial,
            BlueBudget {
                tool_calls: 30,
                actions: 2
            }
        );
    }

    #[test]
    fn full_config_json() {
        let [_, runbook, _] = samples::tournament_configs();

        assert_json(
            &runbook,
            json!({
                "name": "Red AI vs Blue runbook",
                "series": "december-eval",
                "red": {
                    "kind": "ai",
                    "model": "claude-sonnet-5-5",
                    "connection": "api_credits"
                },
                "blue": { "kind": "runbook" },
                "rounds": 20,
                "max_round_duration_ms": 600_000,
                "blue_budget": { "tool_calls": 30, "actions": 4 },
                "faults": [
                    "pod_kill",
                    "network_latency",
                    "packet_loss",
                    "http_error",
                    "cpu_stress",
                    "memory_stress",
                    "bad_config",
                    "scale_to_zero"
                ],
                "alternate_roles": false,
                "rules": {
                    "preset": "standard",
                    "max_faults": 2,
                    "intensity": "full",
                    "referee_repairs": true,
                    "relaxed_pairs": false
                }
            }),
        );
    }

    #[test]
    fn a_hand_written_config_only_needs_its_players() {
        let config: TournamentConfig = serde_json::from_value(json!({
            "red": { "kind": "random", "seed": 7 },
            "blue": { "kind": "ai", "model": "claude-opus-5-5" }
        }))
        .unwrap();

        assert_eq!(
            config,
            TournamentConfig::new(
                RedPlayer::Random { seed: Some(7) },
                BluePlayer::Ai(AiPlayer::new("claude-opus-5-5")),
            )
        );
        assert_eq!(config.name, None);
        assert_eq!(config.series, None);
        assert_eq!(config.rounds, 20);
        assert_eq!(config.max_round_duration_ms, 600_000);
        assert_eq!(config.blue_budget, BlueBudget::default());
        assert_eq!(config.faults.len(), 8);
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn a_config_without_players_is_rejected() {
        let no_blue = json!({ "red": { "kind": "random" } });

        assert!(serde_json::from_value::<TournamentConfig>(json!({})).is_err());
        assert!(serde_json::from_value::<TournamentConfig>(no_blue).is_err());
    }

    #[test]
    fn faults_are_a_set_in_catalogue_order() {
        let config: TournamentConfig = serde_json::from_value(json!({
            "red": { "kind": "random" },
            "blue": { "kind": "runbook" },
            "faults": ["scale_to_zero", "pod_kill", "scale_to_zero"]
        }))
        .unwrap();

        assert_eq!(
            config.faults,
            BTreeSet::from([FaultKind::PodKill, FaultKind::ScaleToZero])
        );
        assert_eq!(
            serde_json::to_value(&config).unwrap()["faults"],
            json!(["pod_kill", "scale_to_zero"])
        );
    }

    #[test]
    fn unknown_fault_kinds_and_connections_are_rejected() {
        let unknown_fault = json!({
            "red": { "kind": "random" },
            "blue": { "kind": "runbook" },
            "faults": ["disk_full"]
        });
        let unknown_connection =
            json!({ "kind": "ai", "model": "claude-opus-5-5", "connection": "bedrock" });

        assert!(serde_json::from_value::<TournamentConfig>(unknown_fault).is_err());
        assert!(serde_json::from_value::<BluePlayer>(unknown_connection).is_err());
    }

    #[test]
    fn the_default_config_is_the_default_match_of_the_design() {
        let config = TournamentConfig::default();

        assert_eq!(config.ai(Side::Red).unwrap().model, "claude-sonnet-5-5");
        assert_eq!(config.ai(Side::Blue).unwrap().model, "claude-opus-5-5");
        assert_eq!(
            config.ai(Side::Red).unwrap().connection,
            Connection::ApiCredits
        );
        assert_eq!(config.rounds, 20);
        assert_eq!(config.max_round_duration_ms, 10 * 60 * 1000);
        assert_eq!(
            config.blue_budget,
            BlueBudget {
                tool_calls: 30,
                actions: 4
            }
        );
        assert_eq!(config.faults.len(), FaultKind::ALL.len());
        assert_eq!(config.problems(), []);
    }

    #[test]
    fn ai_returns_the_model_player_of_a_side() {
        let [_, runbook, random] = samples::tournament_configs();

        assert_eq!(
            runbook.ai(Side::Red),
            Some(&AiPlayer::new("claude-sonnet-5-5"))
        );
        assert_eq!(runbook.ai(Side::Blue), None);
        assert_eq!(random.ai(Side::Red), None);
        assert_eq!(random.ai(Side::Blue).unwrap().model, "claude-opus-5-5");
    }

    #[test]
    fn the_three_matchups_of_the_evaluation_are_valid() {
        for config in samples::tournament_configs() {
            assert_eq!(config.problems(), [], "{config:?}");
            assert_eq!(config.series.as_deref(), Some("december-eval"));
        }
    }

    #[test]
    fn rounds_are_bounded() {
        let with_rounds = |rounds| TournamentConfig {
            rounds,
            ..TournamentConfig::default()
        };

        for rounds in [1, 3, 5, 10, 20] {
            assert_eq!(with_rounds(rounds).validate(), Ok(()));
        }
        for rounds in [0, 21, u32::MAX] {
            assert_eq!(
                with_rounds(rounds).validate(),
                Err(ConfigError::Rounds { rounds })
            );
        }
    }

    #[test]
    fn at_least_one_fault_must_be_allowed() {
        let none = TournamentConfig {
            faults: BTreeSet::new(),
            ..TournamentConfig::default()
        };
        let one = TournamentConfig {
            faults: BTreeSet::from([FaultKind::BadConfig]),
            ..TournamentConfig::default()
        };

        assert_eq!(none.validate(), Err(ConfigError::NoFault));
        assert_eq!(one.validate(), Ok(()));
    }

    #[test]
    fn durations_and_tool_calls_cannot_be_zero() {
        let no_time = TournamentConfig {
            max_round_duration_ms: 0,
            ..TournamentConfig::default()
        };
        let no_calls = TournamentConfig {
            blue_budget: BlueBudget {
                tool_calls: 0,
                actions: 0,
            },
            ..TournamentConfig::default()
        };
        let no_actions = TournamentConfig {
            blue_budget: BlueBudget {
                tool_calls: 30,
                actions: 0,
            },
            ..TournamentConfig::default()
        };

        assert_eq!(no_time.validate(), Err(ConfigError::RoundDuration));
        assert_eq!(no_calls.validate(), Err(ConfigError::ToolCalls));
        assert_eq!(no_actions.validate(), Ok(()));
    }

    #[test]
    fn labels_and_models_cannot_be_blank_or_too_long() {
        let blank_name = TournamentConfig {
            name: Some("  ".to_owned()),
            ..TournamentConfig::default()
        };
        let long_series = TournamentConfig {
            series: Some("é".repeat(65)),
            ..TournamentConfig::default()
        };
        let longest_series = TournamentConfig {
            series: Some("é".repeat(64)),
            ..TournamentConfig::default()
        };
        let blank_model = TournamentConfig {
            blue: BluePlayer::Ai(AiPlayer::new(" ")),
            ..TournamentConfig::default()
        };

        assert_eq!(
            blank_name.validate(),
            Err(ConfigError::Label { field: "name" })
        );
        assert_eq!(
            long_series.validate(),
            Err(ConfigError::Label { field: "series" })
        );
        assert_eq!(longest_series.validate(), Ok(()));
        assert_eq!(
            blank_model.validate(),
            Err(ConfigError::BlankModel { side: Side::Blue })
        );
    }

    #[test]
    fn blue_is_told_each_defence_in_place() {
        assert_eq!(Defences::default().blue_brief(), None);
        let brief = Defences::ALL.blue_brief().unwrap();
        assert!(brief.contains("spare copies"));
        assert!(brief.contains("notification queue"));
        assert!(brief.contains("config guard"));
        assert!(brief.contains("parried"));
    }

    #[test]
    fn defences_parry_what_they_cover_and_nothing_else() {
        use crate::Service;
        let all = Defences::ALL;
        for kind in FaultKind::ALL {
            assert!(all.parries(kind, Service::Tasks), "{kind:?}");
            assert!(all.parries(kind, Service::Notifier), "{kind:?}");
        }
        assert!(all.parries(FaultKind::PodKill, Service::Gateway));
        assert!(all.parries(FaultKind::BadConfig, Service::Gateway));
        assert!(!all.parries(FaultKind::NetworkLatency, Service::Gateway));
        assert!(!Defences::default().parries(FaultKind::PodKill, Service::Tasks));
        assert_eq!(all.count(), 3);
    }

    #[test]
    fn problems_lists_every_broken_rule_in_field_order() {
        let config = TournamentConfig {
            defences: Default::default(),
            name: Some(String::new()),
            series: None,
            red: RedPlayer::Ai(AiPlayer::new("")),
            blue: BluePlayer::Runbook,
            rounds: 0,
            max_round_duration_ms: 0,
            blue_budget: BlueBudget {
                tool_calls: 0,
                actions: 4,
            },
            faults: BTreeSet::new(),
            alternate_roles: true,
            rules: Rules {
                max_faults: 0,
                ..Rules::default()
            },
        };

        assert_eq!(
            config.problems(),
            [
                ConfigError::Label { field: "name" },
                ConfigError::BlankModel { side: Side::Red },
                ConfigError::Rounds { rounds: 0 },
                ConfigError::RoundDuration,
                ConfigError::ToolCalls,
                ConfigError::NoFault,
                ConfigError::AlternateRolesNeedModels,
                ConfigError::MaxFaults { max_faults: 0 },
            ]
        );
        assert_eq!(config.validate(), Err(ConfigError::Label { field: "name" }));
    }

    fn head_to_head(rounds: u32) -> TournamentConfig {
        TournamentConfig {
            rounds,
            alternate_roles: true,
            ..TournamentConfig::default()
        }
    }

    #[test]
    fn alternating_roles_swaps_the_two_models_in_the_even_rounds() {
        let config = head_to_head(4);
        let sonnet = AiPlayer::new(TournamentConfig::DEFAULT_RED_MODEL);
        let opus = AiPlayer::new(TournamentConfig::DEFAULT_BLUE_MODEL);

        for number in [1, 3] {
            let players = config.players_in_round(number);
            assert_eq!(players.red, RedPlayer::Ai(sonnet.clone()), "round {number}");
            assert_eq!(players.blue, BluePlayer::Ai(opus.clone()), "round {number}");
            assert!(!config.swaps_in_round(number));
        }
        for number in [2, 4] {
            let players = config.players_in_round(number);
            assert_eq!(players.red, RedPlayer::Ai(opus.clone()), "round {number}");
            assert_eq!(
                players.blue,
                BluePlayer::Ai(sonnet.clone()),
                "round {number}"
            );
            assert_eq!(players.ai(Side::Red), Some(&opus));
            assert!(config.swaps_in_round(number));
        }

        let fixed = TournamentConfig::default();
        assert!(!fixed.swaps_in_round(2));
        assert_eq!(fixed.players_in_round(2).red, RedPlayer::Ai(sonnet.clone()));
    }

    #[test]
    fn each_pair_of_rounds_gets_one_kind_in_turn() {
        let config = TournamentConfig {
            faults: [
                FaultKind::PodKill,
                FaultKind::CpuStress,
                FaultKind::HttpError,
            ]
            .into_iter()
            .collect(),
            ..head_to_head(8)
        };

        let kinds: Vec<Option<FaultKind>> = (1..=8).map(|n| config.pair_fault(n)).collect();

        // In the order of `FaultKind`: pod_kill, http_error, cpu_stress.
        assert_eq!(
            kinds,
            [
                FaultKind::PodKill,
                FaultKind::PodKill,
                FaultKind::HttpError,
                FaultKind::HttpError,
                FaultKind::CpuStress,
                FaultKind::CpuStress,
                FaultKind::PodKill,
                FaultKind::PodKill,
            ]
            .map(Some)
        );
        assert_eq!(TournamentConfig::default().pair_fault(1), None);
        let single = TournamentConfig {
            faults: [FaultKind::BadConfig].into_iter().collect(),
            ..head_to_head(4)
        };
        assert_eq!(single.pair_fault(4), Some(FaultKind::BadConfig));
    }

    #[test]
    fn alternating_roles_needs_two_models_and_an_even_number_of_rounds() {
        assert_eq!(head_to_head(20).validate(), Ok(()));
        assert_eq!(
            head_to_head(5).problems(),
            [ConfigError::AlternateRolesOddRounds { rounds: 5 }]
        );
        let baseline = TournamentConfig {
            blue: BluePlayer::Runbook,
            ..head_to_head(4)
        };
        assert_eq!(baseline.problems(), [ConfigError::AlternateRolesNeedModels]);
        assert_eq!(
            ConfigError::AlternateRolesOddRounds { rounds: 5 }.to_string(),
            "alternate_roles needs an even number of rounds, got 5"
        );
        // Left out, it is off.
        let read: TournamentConfig = serde_json::from_value(json!({
            "red": { "kind": "ai", "model": "claude-sonnet-5-5" },
            "blue": { "kind": "runbook" }
        }))
        .unwrap();
        assert!(!read.alternate_roles);
    }

    #[test]
    fn the_presets_set_every_rule_and_the_standard_ones_are_the_default() {
        assert_eq!(Rules::default(), Rules::of(RulesPreset::Standard));
        let max = Rules::of(RulesPreset::Max);
        assert!(!max.referee_repairs && max.relaxed_pairs && max.allows_combined());
        let restricted = Rules::of(RulesPreset::Restricted);
        assert_eq!(restricted.max_faults, 1);
        assert_eq!(restricted.intensity, IntensityLevel::Gentle);
        assert!(!restricted.allows_combined());
        // A partial object keeps the standard value of every field left out.
        let read: Rules = serde_json::from_value(json!({ "referee_repairs": false })).unwrap();
        assert_eq!(read.max_faults, 2);
        assert!(!read.referee_repairs);
    }

    #[test]
    fn max_faults_is_one_or_two() {
        let config = TournamentConfig {
            rules: Rules {
                max_faults: 3,
                ..Rules::default()
            },
            ..TournamentConfig::default()
        };
        assert_eq!(
            config.problems(),
            [ConfigError::MaxFaults { max_faults: 3 }]
        );
        assert_eq!(
            ConfigError::MaxFaults { max_faults: 0 }.to_string(),
            "rules.max_faults must be 1 or 2, got 0"
        );
    }

    #[test]
    fn error_messages_name_the_field() {
        assert_eq!(
            ConfigError::Rounds { rounds: 21 }.to_string(),
            "rounds must be between 1 and 20, got 21"
        );
        assert_eq!(
            ConfigError::BlankModel { side: Side::Blue }.to_string(),
            "blue.model must not be blank"
        );
        assert_eq!(
            ConfigError::ModelNotOnConnection {
                side: Side::Red,
                model: "llama3.3".to_owned(),
                connection: Connection::ApiCredits,
            }
            .to_string(),
            "red.model `llama3.3` is not offered on the `api_credits` connection"
        );
    }
}
