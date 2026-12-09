//! The agent of the side the process plays.

use std::fmt;

use common::Side;
use thiserror::Error;

use super::config::AgentConfig;
use crate::blue_loop::{BlueAgent, BlueError};
use crate::llm::{Llm, Models};
use crate::red::{RedAgent, RedError};
use crate::referee_client::Referee;
use crate::usage::UsageReporter;

/// The agent of one side, built from its [`AgentConfig`]: Red's loop or
/// Blue's, over the same referee client, model and usage reporter.
pub enum SideAgent<R, L> {
    /// Red's agent: one attack per round.
    Red(RedAgent<R, L>),
    /// Blue's agent: one investigation per round.
    Blue(BlueAgent<L, R>),
}

impl<R, L> fmt::Debug for SideAgent<R, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = match self {
            Self::Red(_) => Side::Red,
            Self::Blue(_) => Side::Blue,
        };
        f.debug_tuple("SideAgent").field(&side).finish()
    }
}

/// Why an agent stopped: what [`RedAgent::run`] or [`BlueAgent::run`]
/// returned. Waiting does not fix any of it; see [`super::supervise`] for
/// what the process does then.
#[derive(Debug, Error)]
pub enum AgentStopped {
    /// Red's agent stopped.
    #[error(transparent)]
    Red(#[from] RedError),
    /// Blue's agent stopped.
    #[error(transparent)]
    Blue(#[from] BlueError),
}

impl<R: Referee, L: Llm> SideAgent<R, L> {
    /// The agent `config` describes, playing each round with the model
    /// `models` gives for it through `referee`, which must hold the key of
    /// that side, as must the client of `usage`.
    ///
    /// # Errors
    ///
    /// [`BlueError::Prompt`] when Blue's prompt cannot be rendered from the
    /// values of its placeholders; the configuration checks them first.
    pub fn new(
        config: &AgentConfig,
        referee: R,
        models: impl Into<Models<L>>,
        usage: UsageReporter,
    ) -> Result<Self, BlueError> {
        match config {
            AgentConfig::Red(red) => Ok(Self::Red(RedAgent::new(
                referee,
                models,
                usage,
                red.clone(),
            ))),
            AgentConfig::Blue(blue) => {
                BlueAgent::new(models, referee, usage, blue.clone()).map(Self::Blue)
            }
        }
    }

    /// The side the agent plays.
    #[must_use]
    pub const fn side(&self) -> Side {
        match self {
            Self::Red(_) => Side::Red,
            Self::Blue(_) => Side::Blue,
        }
    }

    /// Plays every turn of the side until something cannot be fixed by
    /// waiting, and returns it. Stop the agent by dropping the future: a new
    /// agent takes over from the state of the referee.
    pub async fn run(self) -> AgentStopped {
        match self {
            Self::Red(red) => AgentStopped::Red(red.run().await),
            Self::Blue(blue) => AgentStopped::Blue(blue.run().await),
        }
    }
}
