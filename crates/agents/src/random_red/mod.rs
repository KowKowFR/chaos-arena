//! The random Red baseline: a Red player that injects a fault drawn at
//! random among those the referee allows.
//!
//! Red is normally driven by a model. This player is the control it is
//! compared with: one of the tournament matchups plays it against the
//! model-driven Blue. It uses no model, so it sends no reasoning text and
//! reports no usage.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`RandomRed`] | The player: a loop over the [`Referee`](crate::referee_client::Referee) trait |
//! | [`RandomRedConfig`] | Its configuration: the seed, and the limits of its patience |
//! | [`AllowedFaults`] | What may be drawn in a round, in a canonical order, and the draw |
//! | [`DrawRng`] | The generator, and the stream of each attempt of each round |
//! | [`attack_for_round`] | The baseline as a pure function of seed, round number and briefing |
//! | [`JUSTIFICATION`] | The sentence every attack of the baseline carries |
//!
//! ```
//! use agents::random_red::{RandomRed, RandomRedConfig, TurnOutcome};
//! use agents::referee_client::fake::FakeReferee;
//! use common::agent_api::{CatalogueEntry, IntensityBounds, RedBriefing};
//! use common::{FaultKind, Service, Side};
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), agents::random_red::RandomRedError> {
//! let briefing = RedBriefing {
//!     catalogue: vec![CatalogueEntry {
//!         kind: FaultKind::PacketLoss,
//!         targets: vec![Service::Tasks, Service::Notifier],
//!         intensity: Some(IntensityBounds { unit: "percent".to_owned(), min: 5, max: 50 }),
//!         available: true,
//!         combinable: true,
//!     }],
//!     cluster_state: String::new(),
//!     history: Vec::new(),
//!     pair_rules: Vec::new(),
//! };
//! let referee = FakeReferee::new();
//! referee.start_round_awaiting_attack(briefing);
//!
//! let mut red = RandomRed::new(referee.client(Side::Red), RandomRedConfig::new(42));
//! let turn = red.play_next_turn().await?;
//!
//! let TurnOutcome::Accepted(attack) = turn.outcome else { panic!("refused") };
//! assert_eq!(attack.kind, FaultKind::PacketLoss);
//! assert_eq!(referee.attack(), Some(attack));
//! # Ok(())
//! # }
//! ```
//!
//! # What "random" means
//!
//! Three uniform draws, in this order: a kind among the kinds the briefing
//! allows, a target among the targets of that kind, an intensity among the
//! integers of that kind's bounds (both included; none for a kind that takes
//! none). Every allowed kind is therefore as likely as the others, whatever
//! its number of targets or the width of its bounds.
//!
//! The reason is that tournament results are aggregated per fault kind: this
//! gives each kind the same expected number of rounds. A uniform draw over
//! all valid (kind, target, intensity) combinations would spend almost every
//! round on the kinds with the widest intensity range, and leave the kinds
//! without intensity with no data.
//!
//! "Allowed" is what the catalogue of the briefing says: see
//! [`AllowedFaults`]. The rule "same kind not twice in a row" is the
//! referee's, and reaches the player as the `available` flag of the entry.
//!
//! # What the seed guarantees
//!
//! **The attack submitted first in a round is a function of the seed, the
//! number of the round in its tournament and the catalogue of its briefing,
//! and of nothing else** ([`attack_for_round`]). The same seed and the same
//! briefings give the same attacks, on any machine, in any process, with any
//! version of the dependencies.
//!
//! What makes it hold:
//!
//! - **A fixed generator.** [`DrawRng`] is SplitMix64, written in this
//!   module with integer arithmetic only. No random-number crate is
//!   involved, so no upgrade can change a draw. The tests pin its output,
//!   and the attacks of two seeds over twelve rounds.
//! - **No hidden input.** No clock, no round id (it differs from one run to
//!   the next; the round *number* does not), no hash-map order. The
//!   catalogue is put in a canonical order first (kinds and targets sorted
//!   by their wire names), so the order in which the referee lists them is
//!   not an input. The cluster state and the history are not inputs either.
//! - **No state kept between rounds.** Each round draws from a stream
//!   derived from (seed, round number, attempt). A process that starts in the
//!   middle of a tournament, after a crash or a resumed tournament, draws
//!   what the process it replaces would have drawn. This is why a
//!   long-lived generator was not used: its state would be lost with the
//!   process, or would have to be stored.
//!
//! What happens in a real tournament, and what the guarantee becomes:
//!
//! | Event | What the player does | Reproducibility |
//! | --- | --- | --- |
//! | The referee refuses an attack the briefing allowed | Takes out what was refused ([`AllowedFaults::refuse`]) and draws again from the stream of the next attempt, with a new idempotency key, at most [`RandomRedConfig::max_attempts`] attacks per round | The attacks of the round are a function of the seed, the round number, the catalogue and the referee's refusals |
//! | The answer to an attack is lost, or the request is | Sends the same request again: same attack, same idempotency key. Nothing is drawn | Unchanged: the referee answers a key once |
//! | The process restarts between two rounds | Nothing special | Unchanged: nothing was kept |
//! | The process restarts in the middle of a round | Plays the round again from its first attempt. An attack that was accepted already moved the round on, and it is no longer Red's turn. One that was refused is submitted and refused again, then the next attempt follows | Unchanged: the round ends on the attack it would have ended on |
//!
//! The seed belongs to the configuration of the tournament
//! ([`RandomRedConfig::seed`]) and must be stored with its results: without
//! it they cannot be reproduced. The player writes it in its log lines, and
//! never in what it sends to the referee.
//!
//! # When the referee does not cooperate
//!
//! The referee is the authority, and the player never insists:
//!
//! - a refused attack is never submitted again in the round, and a round
//!   gets a bounded number of attacks;
//! - when nothing can be submitted, the player logs it and lets the attack
//!   phase time out;
//! - `wrong_phase` and `round_finished` end the turn normally;
//! - a rejected key, or the key of the other side, stops the player
//!   ([`RandomRedError`]);
//! - when no answer comes back, the referee client has already retried; the
//!   player sends the same request a few more times, with growing pauses,
//!   then gives up on the round.

mod choice;
mod player;
mod rng;

pub use choice::{attack_for_round, AllowedFaults, JUSTIFICATION};
pub(crate) use player::{send_patiently, wait_patiently, Failure};
pub use player::{
    RandomRed, RandomRedConfig, RandomRedError, Turn, TurnOutcome, DEFAULT_MAX_ATTEMPTS,
    DEFAULT_RESEND_LIMIT, DEFAULT_RESEND_PAUSE,
};
pub use rng::DrawRng;
