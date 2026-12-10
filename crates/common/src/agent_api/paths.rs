//! Paths of the agent endpoints, from the root of the referee.

use crate::RoundId;

/// Prefix of every agent endpoint.
pub const BASE: &str = "/agents";

/// `GET`: the round being played, as the calling side may see it. Long-poll.
pub const CURRENT_ROUND: &str = "/agents/rounds/current";

/// `POST`: the usage of one model call.
pub const USAGE: &str = "/agents/usage";

/// `POST`: the Claude models the agents' API key can use.
pub const MODELS: &str = "/agents/models";

/// `GET`: what Red needs to choose its attack for `round`.
#[must_use]
pub fn briefing(round: RoundId) -> String {
    format!("{BASE}/rounds/{round}/briefing")
}

/// `POST`: Red's attack for `round`.
#[must_use]
pub fn attack(round: RoundId) -> String {
    format!("{BASE}/rounds/{round}/attack")
}

/// `POST`: one tool call in `round`.
#[must_use]
pub fn tools(round: RoundId) -> String {
    format!("{BASE}/rounds/{round}/tools")
}

/// `POST`: Blue's diagnosis for `round`.
#[must_use]
pub fn diagnosis(round: RoundId) -> String {
    format!("{BASE}/rounds/{round}/diagnosis")
}

/// `POST`: a chunk of an agent's reasoning text in `round`.
#[must_use]
pub fn text(round: RoundId) -> String {
    format!("{BASE}/rounds/{round}/text")
}

#[cfg(test)]
mod tests {
    use super::{attack, briefing, diagnosis, text, tools, BASE, CURRENT_ROUND, MODELS, USAGE};
    use crate::testing::round_id;

    #[test]
    fn fixed_paths_sit_under_the_base() {
        assert_eq!(BASE, "/agents");
        assert_eq!(CURRENT_ROUND, "/agents/rounds/current");
        assert_eq!(USAGE, "/agents/usage");
        assert_eq!(MODELS, "/agents/models");
    }

    #[test]
    fn round_paths_carry_the_round_id() {
        let round = "/agents/rounds/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

        assert_eq!(briefing(round_id()), format!("{round}/briefing"));
        assert_eq!(attack(round_id()), format!("{round}/attack"));
        assert_eq!(tools(round_id()), format!("{round}/tools"));
        assert_eq!(diagnosis(round_id()), format!("{round}/diagnosis"));
        assert_eq!(text(round_id()), format!("{round}/text"));
    }
}
