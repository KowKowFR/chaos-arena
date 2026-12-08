//! The state file of a run: what the runner sent to the referee and what it
//! got back, so that a run can be resumed after anything that stops the
//! process.
//!
//! `state.json` sits in the output directory, next to the exports. It is
//! rewritten atomically ([`write_atomic`]) after every step, before the next
//! request: the step that matters most, [`Step::Creating`], is on the disk
//! before the creation is sent, so a creation whose answer is lost is never
//! forgotten.
//!
//! ```json
//! {
//!   "format": 1,
//!   "runner_version": "0.1.0",
//!   "referee": "http://127.0.0.1:8080/",
//!   "started_at": "2026-12-10T21:02:11Z",
//!   "updated_at": "2026-12-10T23:14:52Z",
//!   "matchups": [
//!     {
//!       "label": "1-red-ai-vs-blue-ai",
//!       "config_file": "crates/eval/configs/1-red-ai-vs-blue-ai.toml",
//!       "config": { "name": "Red AI vs Blue AI", "...": "..." },
//!       "file_rounds": 20,
//!       "step": { "state": "running", "tournament_id": "0193…", "origin": "created", "since": "…" }
//!     }
//!   ]
//! }
//! ```

use std::path::{Path, PathBuf};

use common::read_api::{Tournament, TournamentConfig};
use common::{Timestamp, TournamentId};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::{differences, MatchupFile};
use crate::cost::Measured;
use crate::files::{write_atomic, FilesError};
use crate::format::date_time;

/// Name of the state file in the output directory.
pub const STATE_FILE: &str = "state.json";

/// Version of the layout of the state file.
pub const FORMAT: u32 = 1;

/// How the runner learned the id of a tournament.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// From the answer to its creation.
    Created,
    /// The answer to its creation was lost; the runner found it as the
    /// latest tournament of the referee, with the configuration it sent.
    Recovered,
    /// Given on the command line (`--adopt`).
    Adopted,
}

/// Where a matchup stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Step {
    /// Nothing was sent to the referee for this matchup.
    Pending,
    /// A creation is being sent, or was sent without an answer.
    Creating {
        /// When the runner decided to send it.
        requested_at: Timestamp,
        /// The latest tournament of the referee just before: a tournament
        /// created by this request is a later one.
        latest_before: Option<TournamentId>,
    },
    /// The tournament exists and is not over, as far as the runner knows.
    Running {
        /// The tournament.
        tournament_id: TournamentId,
        /// How the runner learned it.
        origin: Origin,
        /// When the runner learned it.
        since: Timestamp,
    },
    /// The tournament is over; its exports are not written yet.
    Ended {
        /// The tournament, as the referee described it at its end.
        tournament: Tournament,
    },
    /// The tournament is over and its exports are written.
    Exported {
        /// The tournament, as the referee described it at its end.
        tournament: Tournament,
        /// When the exports were written.
        exported_at: Timestamp,
        /// The folder of the exports.
        folder: PathBuf,
        /// What the matchup measured.
        measured: Measured,
    },
}

impl Step {
    /// The tournament of the matchup, once it is known.
    #[must_use]
    pub const fn tournament_id(&self) -> Option<TournamentId> {
        match self {
            Self::Pending | Self::Creating { .. } => None,
            Self::Running { tournament_id, .. } => Some(*tournament_id),
            Self::Ended { tournament } | Self::Exported { tournament, .. } => Some(tournament.id),
        }
    }

    /// Whether a tournament may still have to be created for the matchup.
    #[must_use]
    pub const fn needs_creation(&self) -> bool {
        matches!(self, Self::Pending | Self::Creating { .. })
    }

    /// One line for people.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Pending => "not created yet".to_owned(),
            Self::Creating { requested_at, .. } => format!(
                "creation sent at {} without an answer: to be checked before anything else",
                date_time(*requested_at)
            ),
            Self::Running {
                tournament_id,
                origin,
                since,
            } => {
                let how = match origin {
                    Origin::Created => "created",
                    Origin::Recovered => "found after a lost answer",
                    Origin::Adopted => "adopted",
                };
                format!(
                    "tournament {tournament_id} running ({how} at {})",
                    date_time(*since)
                )
            }
            Self::Ended { tournament } => format!(
                "tournament {} {}, not exported yet",
                tournament.id, tournament.status
            ),
            Self::Exported {
                tournament, folder, ..
            } => {
                let reason = tournament
                    .stop_reason
                    .as_ref()
                    .map(|reason| format!(" ({reason})"))
                    .unwrap_or_default();
                format!(
                    "tournament {} {}{reason}, exported to {}",
                    tournament.id,
                    tournament.status,
                    folder.display()
                )
            }
        }
    }
}

/// One matchup of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchupState {
    /// Label of the matchup: the name of its configuration file.
    pub label: String,
    /// The configuration file, as given on the command line.
    pub config_file: PathBuf,
    /// The configuration sent to the referee, overrides applied.
    pub config: TournamentConfig,
    /// The number of rounds of the file, which a shortened run extrapolates
    /// to.
    pub file_rounds: u32,
    /// Where the matchup stands.
    pub step: Step,
}

/// The state of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunState {
    /// Version of the layout: [`FORMAT`].
    pub format: u32,
    /// Version of the runner that wrote the file last.
    pub runner_version: String,
    /// The referee, as the runner reached it last.
    pub referee: String,
    /// When the run was started.
    pub started_at: Timestamp,
    /// When the file was written last.
    pub updated_at: Timestamp,
    /// The matchups, in the order they are played.
    pub matchups: Vec<MatchupState>,
}

/// Why the state file cannot be used.
#[derive(Debug, Error)]
pub enum StateError {
    /// The file cannot be read or written.
    #[error(transparent)]
    Files(#[from] FilesError),
    /// The file is not a state file of this runner.
    #[error("{} is not a state file this runner can read: {message}", path.display())]
    Unreadable {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        message: String,
    },
    /// The file describes another run than the one asked for.
    #[error("{0}")]
    Mismatch(String),
    /// A label of the command line is not a matchup of the run.
    #[error("`{label}` is not a matchup of this run (its matchups are: {known})")]
    UnknownLabel {
        /// The label.
        label: String,
        /// The labels of the run.
        known: String,
    },
}

impl RunState {
    /// A run of `plan` where nothing has been sent yet.
    #[must_use]
    pub fn new(plan: &[MatchupFile], referee: &str, now: Timestamp) -> Self {
        Self {
            format: FORMAT,
            runner_version: crate::export::RUNNER_VERSION.to_owned(),
            referee: referee.to_owned(),
            started_at: now,
            updated_at: now,
            matchups: plan
                .iter()
                .map(|file| MatchupState {
                    label: file.label.clone(),
                    config_file: file.path.clone(),
                    config: file.config.clone(),
                    file_rounds: file.file_rounds,
                    step: Step::Pending,
                })
                .collect(),
        }
    }

    /// The state file of `dir`, when there is one.
    ///
    /// # Errors
    ///
    /// [`StateError::Files`] when it cannot be read,
    /// [`StateError::Unreadable`] when it is not a state file of this
    /// format.
    pub fn load(dir: &Path) -> Result<Option<Self>, StateError> {
        let path = dir.join(STATE_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(FilesError::Io {
                    action: "cannot read",
                    path,
                    source,
                }
                .into())
            }
        };

        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let unreadable = |message: String| StateError::Unreadable {
            path: path.clone(),
            message,
        };
        let format: Format =
            serde_json::from_slice(&bytes).map_err(|error| unreadable(error.to_string()))?;
        if format.format != FORMAT {
            return Err(unreadable(format!(
                "its format is {}, this runner reads format {FORMAT}",
                format.format
            )));
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| unreadable(error.to_string()))
    }

    /// Writes the state file of `dir`, atomically.
    ///
    /// # Errors
    ///
    /// [`StateError::Files`].
    pub fn save(&mut self, dir: &Path, now: Timestamp) -> Result<(), StateError> {
        self.updated_at = now;
        self.runner_version = crate::export::RUNNER_VERSION.to_owned();
        let mut bytes =
            serde_json::to_vec_pretty(self).map_err(|error| StateError::Unreadable {
                path: dir.join(STATE_FILE),
                message: error.to_string(),
            })?;
        bytes.push(b'\n');
        write_atomic(&dir.join(STATE_FILE), &bytes)?;
        Ok(())
    }

    /// Checks that the file describes `plan`: the same matchups in the same
    /// order, each with the configuration it was started with. A run is
    /// resumed with the files and the options it was started with, or not
    /// at all.
    ///
    /// # Errors
    ///
    /// [`StateError::Mismatch`], with what differs.
    pub fn check_plan(&self, plan: &[MatchupFile], dir: &Path) -> Result<(), StateError> {
        let ours: Vec<&str> = self.matchups.iter().map(|m| m.label.as_str()).collect();
        let asked: Vec<&str> = plan.iter().map(|file| file.label.as_str()).collect();
        if ours != asked {
            return Err(StateError::Mismatch(format!(
                "{} holds a run of the matchups {}, not {}: resume it with the same configuration \
                 files in the same order, or choose another output directory",
                dir.join(STATE_FILE).display(),
                ours.join(", "),
                asked.join(", ")
            )));
        }

        for (matchup, file) in self.matchups.iter().zip(plan) {
            let changed = differences(&matchup.config, &file.config);
            if !changed.is_empty() {
                return Err(StateError::Mismatch(format!(
                    "`{}` was started with another configuration than the one the command line \
                     gives now ({}; the first value is the one it was started with). Resume with \
                     the same files and options (--rounds, --series), or choose another output \
                     directory",
                    matchup.label,
                    changed.join("; ")
                )));
            }
        }
        Ok(())
    }

    /// The position of the matchup `label`.
    ///
    /// # Errors
    ///
    /// [`StateError::UnknownLabel`].
    pub fn position(&self, label: &str) -> Result<usize, StateError> {
        self.matchups
            .iter()
            .position(|matchup| matchup.label == label)
            .ok_or_else(|| StateError::UnknownLabel {
                label: label.to_owned(),
                known: self
                    .matchups
                    .iter()
                    .map(|matchup| matchup.label.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            })
    }

    /// Sets the step of the matchup at `index`.
    pub fn set(&mut self, index: usize, step: Step) {
        if let Some(matchup) = self.matchups.get_mut(index) {
            matchup.step = step;
        }
    }

    /// The step of the matchup at `index`.
    #[must_use]
    pub fn step(&self, index: usize) -> Option<&Step> {
        self.matchups.get(index).map(|matchup| &matchup.step)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use common::read_api::TournamentConfig;

    use super::{MatchupState, Origin, RunState, StateError, Step, FORMAT, STATE_FILE};
    use crate::config::MatchupFile;
    use crate::cost::Measured;
    use crate::testing::{
        ai_vs_ai, ai_vs_runbook, at, finished, matchup_over, stopped, tournament_id, TempDir,
    };

    fn plan() -> Vec<MatchupFile> {
        [("1-ai", ai_vs_ai()), ("2-runbook", ai_vs_runbook())]
            .into_iter()
            .map(|(label, config)| MatchupFile {
                label: label.to_owned(),
                path: format!("configs/{label}.toml").into(),
                file_rounds: config.rounds,
                config,
            })
            .collect()
    }

    fn every_step() -> Vec<Step> {
        let id = tournament_id(1);
        let tournament = finished(id, ai_vs_ai());
        vec![
            Step::Pending,
            Step::Creating {
                requested_at: at("21:00:00"),
                latest_before: Some(tournament_id(9)),
            },
            Step::Creating {
                requested_at: at("21:00:00"),
                latest_before: None,
            },
            Step::Running {
                tournament_id: id,
                origin: Origin::Recovered,
                since: at("21:00:05"),
            },
            Step::Ended {
                tournament: tournament.clone(),
            },
            Step::Exported {
                measured: Measured::of(&matchup_over(tournament.clone()), 20),
                tournament,
                exported_at: at("23:00:00"),
                folder: "runs/1-ai".into(),
            },
        ]
    }

    #[test]
    fn a_new_run_has_every_matchup_pending() {
        let state = RunState::new(&plan(), "http://referee/", at("21:00:00"));

        assert_eq!(state.format, FORMAT);
        assert_eq!(state.referee, "http://referee/");
        assert_eq!(state.started_at, at("21:00:00"));
        assert_eq!(
            state.matchups[1],
            MatchupState {
                label: "2-runbook".to_owned(),
                config_file: "configs/2-runbook.toml".into(),
                config: ai_vs_runbook(),
                file_rounds: 20,
                step: Step::Pending,
            }
        );
        assert!(state.matchups.iter().all(|m| m.step.needs_creation()));
    }

    #[test]
    fn every_step_survives_a_round_trip_through_the_file() {
        let temp = TempDir::new("state-round-trip");
        let mut state = RunState::new(&plan(), "http://referee/", at("21:00:00"));

        for step in every_step() {
            state.set(0, step.clone());
            state.save(temp.path(), at("21:30:00")).unwrap();

            let loaded = RunState::load(temp.path()).unwrap().unwrap();
            assert_eq!(loaded, state);
            assert_eq!(loaded.step(0), Some(&step));
            assert_eq!(loaded.updated_at, at("21:30:00"));
        }
        let text = fs::read_to_string(temp.path().join(STATE_FILE)).unwrap();
        assert!(text.contains("\"state\": \"exported\""), "{text}");
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn no_file_is_no_run_and_a_foreign_file_is_refused() {
        let temp = TempDir::new("state-load");

        assert_eq!(RunState::load(temp.path()).unwrap(), None);

        fs::write(temp.path().join(STATE_FILE), "not json").unwrap();
        assert!(matches!(
            RunState::load(temp.path()),
            Err(StateError::Unreadable { .. })
        ));

        fs::write(temp.path().join(STATE_FILE), r#"{ "format": 2 }"#).unwrap();
        let error = RunState::load(temp.path()).unwrap_err();
        assert!(error.to_string().contains("its format is 2"), "{error}");
    }

    #[test]
    fn steps_say_what_they_know() {
        let steps = every_step();

        assert_eq!(steps[0].tournament_id(), None);
        assert_eq!(steps[1].tournament_id(), None);
        assert_eq!(steps[3].tournament_id(), Some(tournament_id(1)));
        assert_eq!(steps[5].tournament_id(), Some(tournament_id(1)));
        assert!(steps[1].needs_creation());
        assert!(!steps[3].needs_creation());

        assert_eq!(steps[0].describe(), "not created yet");
        assert_eq!(
            steps[1].describe(),
            "creation sent at 2026-12-07 21:00Z without an answer: to be checked before anything else"
        );
        assert_eq!(
            steps[3].describe(),
            format!(
                "tournament {} running (found after a lost answer at 2026-12-07 21:00Z)",
                tournament_id(1)
            )
        );
        assert_eq!(
            steps[4].describe(),
            format!("tournament {} finished, not exported yet", tournament_id(1))
        );
        let stopped_step = Step::Exported {
            tournament: stopped(tournament_id(2), ai_vs_ai(), "the target did not recover"),
            exported_at: at("23:00:00"),
            folder: "runs/1-ai".into(),
            measured: Measured::of(
                &matchup_over(stopped(tournament_id(2), ai_vs_ai(), "x")),
                20,
            ),
        };
        assert_eq!(
            stopped_step.describe(),
            format!(
                "tournament {} stopped (the target did not recover), exported to runs/1-ai",
                tournament_id(2)
            )
        );
    }

    #[test]
    fn a_run_is_resumed_with_the_same_matchups_only() {
        let temp = TempDir::new("state-plan");
        let state = RunState::new(&plan(), "http://referee/", at("21:00:00"));

        assert!(state.check_plan(&plan(), temp.path()).is_ok());

        let reversed: Vec<_> = plan().into_iter().rev().collect();
        let error = state.check_plan(&reversed, temp.path()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("holds a run of the matchups 1-ai, 2-runbook, not 2-runbook, 1-ai"),
            "{error}"
        );

        let mut shortened = plan();
        shortened[1].config = TournamentConfig {
            rounds: 3,
            ..shortened[1].config.clone()
        };
        let error = state.check_plan(&shortened, temp.path()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("`2-runbook` was started with another configuration")
                && error.to_string().contains("rounds: 20, not 3"),
            "{error}"
        );
    }

    #[test]
    fn labels_are_found_or_listed() {
        let mut state = RunState::new(&plan(), "http://referee/", at("21:00:00"));

        assert_eq!(state.position("2-runbook").unwrap(), 1);
        assert_eq!(
            state.position("3-random").unwrap_err().to_string(),
            "`3-random` is not a matchup of this run (its matchups are: 1-ai, 2-runbook)"
        );

        state.set(1, Step::Pending);
        state.set(7, Step::Pending);
        assert_eq!(state.step(1), Some(&Step::Pending));
        assert_eq!(state.step(7), None);
    }
}
