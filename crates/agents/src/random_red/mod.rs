//! The random Red baseline: a Red player that injects a fault drawn at
//! random among those the referee allows.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`AllowedFaults`] | What may be drawn in a round, in a canonical order, and the draw |
//! | [`DrawRng`] | The generator, and the stream of each attempt of each round |
//! | [`attack_for_round`] | The baseline as a pure function of seed, round number and briefing |
//! | [`JUSTIFICATION`] | The sentence every attack of the baseline carries |

mod choice;
mod rng;

pub use choice::{attack_for_round, AllowedFaults, JUSTIFICATION};
pub use rng::DrawRng;
