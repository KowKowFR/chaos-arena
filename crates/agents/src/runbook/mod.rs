//! The runbook Blue baseline: a Blue player that follows fixed rules, the
//! way an on-call engineer follows a runbook.
//!
//! Blue is normally driven by a model. This player is the control it is
//! compared with: the tournament matchup "Red AI vs Blue runbook"
//! (`BluePlayer::Runbook`) plays it. The Blue agent of the agents process
//! plays it in every round whose status names the runbook as Blue's player
//! (`RoundStatus::player`), and its model in the others: one Blue process
//! plays both, round by round. It uses no model, so it reports no usage; it
//! tells the spectators what it does through the text endpoint.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`play_round`] | Blue's turn in one round, over the [`Referee`](crate::referee_client::Referee) trait |
//! | [`RunbookConfig`] | Its configuration: how often it looks, the errors query, the values of the repairs |
//! | [`read_pods`], [`most_errors`] | The readers of the outputs of `pods` and `promql` |
//! | [`Finding`], [`Plan`] | The rules: what was found, and what is done about it |
//!
//! # The rules
//!
//! The pods are read (`pods` without argument) up to
//! [`RunbookConfig::looks`] times, [`RunbookConfig::look_interval`] apart,
//! until one of the first three rules matches. The first rule that matches
//! decides, in this order:
//!
//! | Rule | Signal | Action | Declarations, in order |
//! | --- | --- | --- | --- |
//! | Zero replicas | a service row whose `DESIRED` is `0` | `scale` to 1 replica | `scale_to_zero` |
//! | OOM kill | a pod row whose `LAST_EXIT` is `OOMKilled(...)` | `set_memory_limit` 256 MiB | `memory_stress` |
//! | Crash loop | a pod row whose `STATUS` is `CrashLoopBackOff` | `rollback` | `bad_config`, `cpu_stress`, `packet_loss` |
//! | Most errors | none of the above; the largest series of the 5xx rate by service ([`DEFAULT_ERRORS_QUERY`]) | none | `bad_config`, `http_error`, `pod_kill` |
//! | Quiet | no pod signal and no 5xx (or no reading of them) | none | `network_latency`, `cpu_stress`, `packet_loss` on the gateway |
//!
//! The OOM kill is checked before the crash loop because `memory_stress`
//! shows both, and raising the limit is its repair. When a signal shows on
//! several services, the first one in the order of the table (gateway,
//! tasks, notifier) is named.
//!
//! The action comes first: a repair stops Red's breach points, and an action
//! after a correct declaration is useless, since the fault is no longer
//! active. Then the kinds are declared on the service in order. The next one
//! is declared only after a `partial` grade (the service is right, the kind
//! is not); a `wrong` grade stops the turn, since nothing tells the runbook
//! which other service to name. A turn uses at most `looks + 1` reads, one
//! action and three declarations: 8 calls of the budget of 30 with the
//! defaults, 1 action of 4.
//!
//! # When the referee does not cooperate
//!
//! As for the random Red baseline: a request without an answer is sent
//! again with the same idempotency key a few times; `wrong_phase` and
//! `round_finished` end the turn; a key the referee rejects is returned as
//! an error. A runbook that takes over a round in the middle (the process
//! restarted) does not repeat an action, and skips as many kinds as
//! declarations were already made.

mod player;
mod rules;
mod signals;

pub use player::{
    play_round, RunbookConfig, Turn, TurnEnd, DEFAULT_DEADLINE_MARGIN, DEFAULT_ERRORS_QUERY,
    DEFAULT_LOOKS, DEFAULT_LOOK_INTERVAL, DEFAULT_RESEND_LIMIT, DEFAULT_RESEND_PAUSE,
};
pub use rules::{Finding, Plan, Repair, QUIET_SERVICE};
pub use signals::{most_errors, read_pods, PodSignals};
