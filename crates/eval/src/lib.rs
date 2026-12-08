//! Tournament runner: plays tournaments on the referee from configuration
//! files, waits for them and exports their results.
//!
//! | Module | Role |
//! | --- | --- |
//! | [`app`] | What the commands do around the engine: checks, plan, questions, summary |
//! | [`config`] | Reads the TOML configuration files strictly |
//! | [`api`] | The endpoints of the read API the runner calls, behind a trait |
//! | [`http`] | That trait over HTTP |
//! | [`state`] | The state file that makes a run resumable |
//! | [`run`] | The steps of a run, from any state |
//! | [`export`] | The JSON and CSV exports |
//! | [`cost`] | Credits used, estimated and extrapolated |
//! | [`files`] | Locking, atomic writes and publication in the output directory |
//! | [`format`] | Numbers and times for people |

pub mod api;
pub mod app;
pub mod config;
pub mod cost;
pub mod export;
pub mod files;
pub mod format;
pub mod http;
pub mod run;
pub mod state;

#[cfg(test)]
mod fake;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
pub(crate) mod testing;
