//! The random Red baseline: a Red player that injects a fault drawn at
//! random among those the referee allows.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`DrawRng`] | The generator, and the stream of each attempt of each round |

mod rng;

pub use rng::DrawRng;
