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
//! | Most errors | none of the above; the largest series of the 5xx rate by service ([`DEFAULT_ERRORS_QUERY`]) | none | `bad_config`, `packet_loss`, `network_latency` |
//! | Quiet | no pod signal and no 5xx (or no reading of them) | none | `network_latency`, `http_error`, `cpu_stress` on the gateway |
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
//! # What to expect per fault kind
//!
//! Worked out from the fault catalogue and `docs/observability.md`, not
//! measured. "Solved" is a `correct` declaration; the repair column says
//! whether the action is one the catalogue lists for the kind (otherwise it
//! is a useless action, -10).
//!
//! | Fault | Rule that fires | Repair | Expected |
//! | --- | --- | --- | --- |
//! | `scale_to_zero` | zero replicas, on the first reading | yes (`scale`) | solved on every target |
//! | `memory_stress` | OOM kill, once the container passes its limit (64 to 96 MiB against 256 MiB or more allocated: seconds) | yes (`set_memory_limit`) | solved on every target |
//! | `bad_config` | most errors: the target counts its own 5xx, but so does every caller | no action | solved on the gateway; on tasks and notifier the gateway counts at least as many 5xx and is named: `wrong` |
//! | `network_latency` | quiet, or most errors once requests pass 2 s | no action | solved on the gateway (first or third declaration); `wrong` elsewhere |
//! | `cpu_stress` | quiet, or crash loop when the liveness probe starves | `rollback` is useless | solved on the gateway, after two `partial`; `wrong` elsewhere |
//! | `http_error` | quiet on the gateway (blind), most errors on a caller otherwise | no action | solved on the gateway at the second declaration; `wrong` elsewhere |
//! | `packet_loss` | most errors, often on the gateway | no action | solved on the gateway at the second declaration; `wrong` elsewhere |
//! | `pod_kill` | quiet, or most errors on a caller while the 1-minute rate still holds the burst | no action | not solved: no rule declares it |
//!
//! So about two faults in eight always solved and one target in three for
//! five more: around 45 % of rounds against a uniform Red, and much less
//! against a Red that aims at tasks and notifier, where "the service with
//! the most errors" names their caller. That is the point of a baseline.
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
