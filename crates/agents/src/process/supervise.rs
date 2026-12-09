//! Keeping the agent of the side running for as long as the process runs.

use std::error::Error as StdError;
use std::future::Future;
use std::pin::pin;
use std::time::Duration;

use tokio::time::Instant;
use tracing::{error, info};

use super::agent::{AgentStopped, SideAgent};
use crate::blue_loop::BlueError;
use crate::llm::Llm;
use crate::red::RedError;
use crate::referee_client::Referee;

/// The pause before an agent that stopped is started again, the first time.
pub const FIRST_PAUSE: Duration = Duration::from_secs(10);

/// The longest pause before an agent that stopped is started again: the
/// longest back-off of a container that Kubernetes restarts.
pub const MAX_PAUSE: Duration = Duration::from_secs(5 * 60);

/// An agent that ran this long before it stopped was playing: the next
/// pause is [`FIRST_PAUSE`] again.
pub const STEADY_RUN: Duration = Duration::from_secs(10 * 60);

/// The pause before the next agent starts, when the one that stopped ran
/// for `ran` and started after `previous` (`None` for the first agent).
///
/// [`FIRST_PAUSE`], doubled after each agent that stopped before
/// [`STEADY_RUN`], up to [`MAX_PAUSE`].
#[must_use]
pub fn pause_after(previous: Option<Duration>, ran: Duration) -> Duration {
    match previous {
        Some(previous) if ran < STEADY_RUN => {
            previous.saturating_mul(2).clamp(FIRST_PAUSE, MAX_PAUSE)
        }
        _ => FIRST_PAUSE,
    }
}

impl AgentStopped {
    /// What the operator should look at, in a few words, for the log line
    /// that reports the stop.
    #[must_use]
    pub fn hint(&self) -> &'static str {
        match self {
            Self::Red(RedError::NotRed { .. }) | Self::Blue(BlueError::NotBlue { .. }) => {
                "the referee knows this key as the other side's: give the pod the key of the side \
                 AGENT_SIDE names"
            }
            Self::Red(RedError::Referee(error)) | Self::Blue(BlueError::Referee(error))
                if error.is_authentication() =>
            {
                "the referee refuses the key: the agents and the referee must read the same \
                 secret agent-keys"
            }
            Self::Red(RedError::Referee(_)) | Self::Blue(BlueError::Referee(_)) => {
                "the referee client cannot send requests: check REFEREE_URL"
            }
            Self::Blue(BlueError::Model(_)) => {
                "Blue's model cannot be used: check ANTHROPIC_API_KEY, the model of the tournament \
                 (BLUE_MODEL when it names none) and the credits of the key"
            }
            Self::Blue(BlueError::Prompt(_)) => {
                "Blue's prompt cannot be rendered: check its variables"
            }
        }
    }
}

/// Runs the agent `build` returns until `shutdown` completes, then drops it
/// and returns.
///
/// An agent stops by itself only for a cause that waiting does not fix: the
/// referee refuses its key, the key is the other side's, or Blue's model
/// cannot be used (see [`AgentStopped`]). The process does not exit then:
/// the reason is logged at ERROR with a hint, and a new agent is built and
/// started after a pause ([`pause_after`]: 10 seconds, doubled each time up
/// to 5 minutes). A pod therefore never crash-loops, and plays again on its
/// own once the cause is fixed: a referee given the keys, credits added. A
/// referee that cannot be reached, or that answers `not_found` on a route
/// it does not serve yet, never stops an agent: the agent waits, or gives
/// up the request, and goes on.
///
/// Dropping an agent is safe at any point: the next one takes over from
/// the state of the referee. The model call in flight, if any, is lost with
/// its usage.
///
/// # Errors
///
/// The error of `build`, which the process checked once already when it
/// started: an agent that could be built once can be built again.
pub async fn supervise<R, L, E, B, S>(mut build: B, shutdown: S) -> Result<(), E>
where
    R: Referee,
    L: Llm,
    B: FnMut() -> Result<SideAgent<R, L>, E>,
    S: Future<Output = ()>,
{
    let mut shutdown = pin!(shutdown);
    let mut pause = None;
    loop {
        let agent = build()?;
        let side = agent.side();
        let started = Instant::now();
        let stopped = tokio::select! {
            biased;
            () = &mut shutdown => {
                info!(%side, "the agent is stopped: the process exits");
                return Ok(());
            }
            stopped = agent.run() => stopped,
        };

        let ran = started.elapsed();
        let next = pause_after(pause, ran);
        pause = Some(next);
        error!(
            %side,
            error = &stopped as &(dyn StdError + 'static),
            hint = stopped.hint(),
            ran_ms = millis(ran),
            restart_in_ms = millis(next),
            "the agent stopped; a new one starts after a pause"
        );
        tokio::select! {
            biased;
            () = &mut shutdown => {
                info!(%side, "the process exits while the agent is stopped");
                return Ok(());
            }
            () = tokio::time::sleep(next) => {}
        }
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use common::agent_api::ErrorCode;
    use common::Side;

    use super::*;
    use crate::llm::LlmError;
    use crate::llm::LlmErrorKind;
    use crate::referee_client::RefereeError;

    #[test]
    fn the_pause_doubles_from_ten_seconds_to_five_minutes() {
        let quick = Duration::from_secs(1);
        let mut pause = None;
        let mut pauses = Vec::new();
        for _ in 0..8 {
            let next = pause_after(pause, quick);
            pauses.push(next.as_secs());
            pause = Some(next);
        }

        assert_eq!(pauses, [10, 20, 40, 80, 160, 300, 300, 300]);
    }

    #[test]
    fn an_agent_that_played_for_a_while_restarts_after_the_first_pause() {
        assert_eq!(pause_after(Some(MAX_PAUSE), STEADY_RUN), FIRST_PAUSE);
        assert_eq!(
            pause_after(Some(MAX_PAUSE), STEADY_RUN - Duration::from_secs(1)),
            MAX_PAUSE
        );
        assert_eq!(pause_after(None, Duration::ZERO), FIRST_PAUSE);
    }

    #[test]
    fn each_stop_has_a_hint_that_names_what_to_check() {
        let unauthorized = || RefereeError::from_code(ErrorCode::Unauthorized, "unknown key");
        let cases = [
            (
                AgentStopped::Red(RedError::NotRed { side: Side::Blue }),
                "AGENT_SIDE",
            ),
            (
                AgentStopped::Blue(BlueError::NotBlue { side: Side::Red }),
                "AGENT_SIDE",
            ),
            (
                AgentStopped::Red(RedError::Referee(unauthorized())),
                "agent-keys",
            ),
            (
                AgentStopped::Blue(BlueError::Referee(unauthorized())),
                "agent-keys",
            ),
            (
                AgentStopped::Red(RedError::Referee(RefereeError::Config("bad".to_owned()))),
                "REFEREE_URL",
            ),
            (
                AgentStopped::Blue(BlueError::Model(LlmError::new(
                    LlmErrorKind::QuotaExhausted,
                    "spent",
                ))),
                "ANTHROPIC_API_KEY",
            ),
        ];

        for (stopped, named) in cases {
            assert!(
                stopped.hint().contains(named),
                "{stopped:?}: {}",
                stopped.hint()
            );
        }
    }
}
