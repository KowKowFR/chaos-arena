//! The run: plays the matchups of a plan one after the other, each from the
//! step its state file holds, so that running the same command again
//! resumes it.
//!
//! # The steps of a matchup
//!
//! | Step in the state file | What the runner does |
//! | --- | --- |
//! | `pending` | Asks the referee for its latest tournament (`GET /api/usage?period=tournament`). If that one is running, stops: one tournament at a time, and it is not this run's. Otherwise writes `creating` with that tournament as a marker, then sends the creation, once |
//! | `creating` | A creation may have been received. Asks for the latest tournament again: one created after the marker with the configuration sent is this matchup's (`running`); the marker itself means nothing was created (the creation is sent again, the marker kept); any other tournament leaves a doubt that only a person can lift (`--adopt` or `--forget`) |
//! | `running` | Polls the results until the tournament is over, then exports them |
//! | `ended` | Fetches the results once and exports them |
//! | `exported` | Nothing |
//!
//! The creation is the only request that is not safe to repeat: it is never
//! sent again before the runner has checked that the previous one created
//! nothing. If a creation is sent twice anyway (its first copy landed after
//! the check), the referee refuses the second one with `tournament_running`,
//! and the runner finds the first one as above.
//!
//! # Waiting
//!
//! A failure that time can fix (no answer, a 5xx, a 429) is retried with a
//! growing pause, from the poll interval up to five minutes, for as long as
//! `give_up_after` allows. The runner writes one line when the referee stops
//! answering, a reminder every ten minutes, and one line when it answers
//! again. Ctrl-c stops the runner between two requests, never the
//! tournament: the referee plays it to the end either way.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::read_api::{
    Contender, ErrorCode, MatchupResults, ModelRecord, Tournament, TournamentStatus, UsagePeriod,
    UsageQuery,
};
use common::{Timestamp, TournamentId};
use thiserror::Error;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::api::{ApiError, Creation, RefereeApi, ResultsDocument};
use crate::config::{differences, same_matchup, MatchupFile};
use crate::cost::Measured;
use crate::export::{export_matchup, export_series, ExportError, Exported, Provenance};
use crate::files::FilesError;
use crate::format::{self, clock, date_time, duration, duration_ms, thousands, usd};
use crate::state::{Origin, RunState, StateError, Step};

/// Creations of one matchup sent in one process without a clear answer
/// before the runner gives up.
pub const MAX_CREATION_ATTEMPTS: u32 = 3;

/// How the runner waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Time between two polls of the results of a running tournament, and
    /// the first pause after a failure.
    pub poll_interval: Duration,
    /// Longest pause between two attempts while the referee fails.
    pub max_backoff: Duration,
    /// How long the referee may fail without a break before the runner
    /// gives up.
    pub give_up_after: Duration,
    /// Longest time without a progress line while a tournament runs.
    pub heartbeat: Duration,
    /// Time between two reminders while the referee fails.
    pub outage_report_every: Duration,
    /// Whether the next matchups are played after one is stopped by the
    /// referee.
    pub keep_going: bool,
}

impl Settings {
    /// Default of [`Settings::poll_interval`].
    pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(15);
    /// Default of [`Settings::give_up_after`]: the length of the full run.
    pub const DEFAULT_GIVE_UP_AFTER: Duration = Duration::from_secs(6 * 3600);

    /// The pause after `failures` failures in a row: the poll interval,
    /// doubled at each failure, capped at [`Settings::max_backoff`].
    #[must_use]
    pub fn backoff(&self, failures: u32) -> Duration {
        let factor = 2u32
            .checked_pow(failures.saturating_sub(1))
            .unwrap_or(u32::MAX);
        self.poll_interval
            .checked_mul(factor)
            .unwrap_or(self.max_backoff)
            .min(self.max_backoff)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            poll_interval: Self::DEFAULT_POLL_INTERVAL,
            max_backoff: Duration::from_secs(5 * 60),
            give_up_after: Self::DEFAULT_GIVE_UP_AFTER,
            heartbeat: Duration::from_secs(5 * 60),
            outage_report_every: Duration::from_secs(10 * 60),
            keep_going: false,
        }
    }
}

/// The time of day, behind a trait so that the tests control it.
pub trait Clock: Send + Sync {
    /// Now, in UTC.
    fn now(&self) -> Timestamp;
}

/// The clock of the system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        chrono::Utc::now()
    }
}

/// Tells a run to stop between two requests.
#[derive(Debug, Clone)]
pub struct Cancel {
    receiver: watch::Receiver<bool>,
    _sender: Option<Arc<watch::Sender<bool>>>,
}

impl Cancel {
    /// A token and the sender that triggers it (`send(true)`).
    #[must_use]
    pub fn pair() -> (watch::Sender<bool>, Self) {
        let (sender, receiver) = watch::channel(false);
        (
            sender,
            Self {
                receiver,
                _sender: None,
            },
        )
    }

    /// A token that is never triggered.
    #[must_use]
    pub fn never() -> Self {
        let (sender, receiver) = watch::channel(false);
        Self {
            receiver,
            _sender: Some(Arc::new(sender)),
        }
    }

    /// Whether the run was told to stop.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        *self.receiver.borrow()
    }

    /// Completes when the run is told to stop.
    pub async fn cancelled(&mut self) {
        if self
            .receiver
            .wait_for(|cancelled| *cancelled)
            .await
            .is_err()
        {
            // The sender is gone: nobody can stop the run any more.
            std::future::pending::<()>().await;
        }
    }
}

/// A matchup the referee stopped before its last round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoppedMatchup {
    /// The matchup.
    pub label: String,
    /// Why, as the referee says.
    pub reason: Option<String>,
}

/// What a person has to look at before the run can go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// Another runner holds the output directory.
    Locked {
        /// The directory.
        path: PathBuf,
    },
    /// The referee runs a tournament this run did not start.
    OtherTournament {
        /// The matchup that could not be created.
        label: String,
        /// The tournament that runs.
        running: Box<Tournament>,
    },
    /// A creation got no answer, and the latest tournament of the referee is
    /// not this matchup: the tournament may exist without being findable.
    CreationInDoubt {
        /// The matchup.
        label: String,
        /// When the creation was sent.
        requested_at: Timestamp,
        /// The latest tournament of the referee.
        latest: Box<Tournament>,
    },
    /// The referee does not know the tournament of the matchup.
    UnknownTournament {
        /// The matchup.
        label: String,
        /// The tournament.
        id: TournamentId,
    },
    /// The export folder of the matchup already holds something else.
    ExportsInTheWay {
        /// The matchup, or `series`.
        label: String,
        /// The folder.
        path: PathBuf,
    },
}

fn describe_tournament(tournament: &Tournament) -> String {
    let name = tournament.config.name.as_deref().unwrap_or("no name");
    let series = tournament
        .config
        .series
        .as_deref()
        .map(|series| format!(", series {series}"))
        .unwrap_or_default();
    format!(
        "{} (\"{name}\"{series}, created {}, {})",
        tournament.id,
        date_time(tournament.created_at),
        tournament.status
    )
}

impl fmt::Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Locked { path } => write!(
                f,
                "another runner is using {}: it is probably still waiting in another terminal or \
                 tmux window. Let it work, or stop it with ctrl-c before starting this one",
                path.display()
            ),
            Self::OtherTournament { label, running } => write!(
                f,
                "{label} was not created: the referee is busy with tournament {}, which this run \
                 did not start, and it plays one tournament at a time. Rerun the same command \
                 once that tournament is over",
                describe_tournament(running)
            ),
            Self::CreationInDoubt {
                label,
                requested_at,
                latest,
            } => write!(
                f,
                "{label}: the creation sent at {} got no answer, and the latest tournament of \
                 the referee, {}, is not this matchup. The tournament may exist anyway: the \
                 referee has no endpoint that lists tournaments. Look for it (same name and \
                 series, created after {}): if it exists, rerun with --adopt {label}=<its id>; \
                 if it does not, rerun with --forget {label}",
                date_time(*requested_at),
                describe_tournament(latest),
                date_time(*requested_at)
            ),
            Self::UnknownTournament { label, id } => write!(
                f,
                "{label}: the referee does not know tournament {id}. If --referee points at \
                 another referee, rerun with the right address. If the referee lost its data, \
                 rerun with --forget {label} to play the matchup again"
            ),
            Self::ExportsInTheWay { label, path } => write!(
                f,
                "{label}: {} already exists and does not hold the results of this run. The \
                 runner never overwrites an export: move the folder away, then rerun",
                path.display()
            ),
        }
    }
}

/// Why the runner gave up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GaveUp {
    /// The referee failed for longer than `give_up_after`.
    Unreachable {
        /// The last failure.
        error: ApiError,
        /// How long it failed without a break.
        down_for: Duration,
    },
    /// The referee answered something the runner cannot work with.
    Unexpected {
        /// The matchup.
        label: String,
        /// The answer.
        error: ApiError,
    },
    /// The referee could not be used before anything was started.
    NoReferee {
        /// Its address.
        referee: String,
        /// What failed.
        error: ApiError,
    },
    /// Creations kept failing without a clear answer.
    Creation {
        /// The matchup.
        label: String,
        /// Creations sent.
        attempts: u32,
        /// The last failure.
        error: ApiError,
    },
}

impl fmt::Display for GaveUp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { error, down_for } => write!(
                f,
                "gave up after {} without an answer from the referee (last error: {error}). A \
                 tournament that was running goes on: rerun the same command once the referee \
                 answers again",
                duration(*down_for)
            ),
            Self::Unexpected { label, error } => write!(
                f,
                "{label}: gave up on an answer the runner cannot use: {error}"
            ),
            Self::NoReferee { referee, error } => write!(
                f,
                "cannot use the referee at {referee}: {error}. Nothing was started: check the \
                 address (--referee or ARENA_REFEREE_URL) and the tunnel"
            ),
            Self::Creation {
                label,
                attempts,
                error,
            } => write!(
                f,
                "{label}: gave up after {attempts} creations without a clear answer (last \
                 error: {error}). Check the referee, then rerun the same command: it checks \
                 whether a tournament was created before sending anything"
            ),
        }
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Every matchup finished and is exported.
    Finished,
    /// A dry run: the configuration is valid and nothing was created.
    Checked,
    /// Every matchup played is exported, and the referee stopped some of
    /// them before their last round.
    Stopped {
        /// The stopped matchups.
        matchups: Vec<StoppedMatchup>,
        /// Whether matchups are left to play: the run halted after a stop.
        halted: bool,
    },
    /// Nothing was started: the configuration, the referee or the operator
    /// said no.
    Refused(String),
    /// A person has to look at something before the run can go on.
    Blocked(Blocked),
    /// The runner gave up.
    GaveUp(GaveUp),
    /// The runner was stopped with ctrl-c.
    Interrupted,
}

impl Outcome {
    /// The exit code of the process.
    ///
    /// | Code | Outcome |
    /// | --- | --- |
    /// | 0 | finished, or a dry run that found nothing wrong |
    /// | 3 | refused: nothing was started |
    /// | 4 | stopped by the referee |
    /// | 5 | blocked: a person has to look |
    /// | 6 | gave up |
    /// | 130 | interrupted |
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Finished | Self::Checked => 0,
            Self::Refused(_) => 3,
            Self::Stopped { .. } => 4,
            Self::Blocked(_) => 5,
            Self::GaveUp(_) => 6,
            Self::Interrupted => 130,
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Finished => f.write_str("Done: every matchup finished and is exported."),
            Self::Checked => {
                f.write_str("Dry run: the configuration is valid and nothing was created.")
            }
            Self::Stopped { matchups, halted } => {
                let list: Vec<String> = matchups
                    .iter()
                    .map(|matchup| {
                        format!(
                            "{} ({})",
                            matchup.label,
                            matchup.reason.as_deref().unwrap_or("no reason given")
                        )
                    })
                    .collect();
                write!(
                    f,
                    "Stopped by the referee before the last round: {}. The rounds played are \
                     exported.",
                    list.join(", ")
                )?;
                if *halted {
                    f.write_str(
                        " The next matchups were not started: rerun the same command once the \
                         cluster is healthy to play them (or pass --keep-going).",
                    )?;
                }
                Ok(())
            }
            Self::Refused(message) => f.write_str(message),
            Self::Blocked(blocked) => blocked.fmt(f),
            Self::GaveUp(gave_up) => gave_up.fmt(f),
            Self::Interrupted => f.write_str(
                "Interrupted. A tournament that was running goes on on the referee: rerun the \
                 same command to resume waiting for it and export its results.",
            ),
        }
    }
}

/// A failure of the output directory: the run cannot record what it does.
#[derive(Debug, Error)]
pub enum RunError {
    /// The state file.
    #[error(transparent)]
    State(#[from] StateError),
    /// The exports.
    #[error(transparent)]
    Export(#[from] ExportError),
}

/// Why a step stopped before its end.
enum Halt {
    Interrupted,
    GaveUp { error: ApiError, down_for: Duration },
    Failed(ApiError),
}

/// What the loop of a matchup does next.
enum Flow {
    /// Read the state of the matchup again.
    Again,
    /// The matchup is done: next one.
    Done,
    /// The run ends.
    Stop(Outcome),
}

/// What the latest tournament of the referee says about a creation.
enum Found {
    /// The tournament of the creation.
    Ours(Tournament),
    /// Nothing was created since the marker.
    Nothing,
    /// Another tournament was created since the marker.
    Other(Tournament),
}

struct Outage {
    since: Instant,
    since_at: Timestamp,
    failures: u32,
    reported: Instant,
}

/// Plays a plan against a referee.
pub struct Engine<'a> {
    api: &'a dyn RefereeApi,
    clock: &'a dyn Clock,
    out: &'a mut dyn Write,
    dir: &'a Path,
    referee: &'a str,
    settings: Settings,
    cancel: Cancel,
    outage: Option<Outage>,
}

impl<'a> Engine<'a> {
    /// An engine that writes the exports and the state file in `dir` and
    /// its progress to `out`. `referee` is the address written in the
    /// exports.
    #[must_use]
    pub fn new(
        api: &'a dyn RefereeApi,
        clock: &'a dyn Clock,
        out: &'a mut dyn Write,
        dir: &'a Path,
        referee: &'a str,
        settings: Settings,
        cancel: Cancel,
    ) -> Self {
        Self {
            api,
            clock,
            out,
            dir,
            referee,
            settings,
            cancel,
            outage: None,
        }
    }

    /// Plays every matchup of `plan` from the step `state` gives it, saving
    /// `state` after every step. With `series`, writes the exports of the
    /// whole series once every matchup is exported.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the output directory refuses a write. Everything
    /// else is an [`Outcome`].
    pub async fn run(
        &mut self,
        plan: &[MatchupFile],
        state: &mut RunState,
        series: bool,
    ) -> Result<Outcome, RunError> {
        for (index, file) in plan.iter().enumerate() {
            let more = index + 1 < plan.len();
            let mut attempts = 0;
            loop {
                if self.cancel.is_cancelled() {
                    return Ok(Outcome::Interrupted);
                }
                let Some(step) = state.step(index).cloned() else {
                    break;
                };
                if step.needs_creation() {
                    let folder = self.dir.join(&file.label);
                    if folder.exists() {
                        return Ok(Outcome::Blocked(Blocked::ExportsInTheWay {
                            label: file.label.clone(),
                            path: folder,
                        }));
                    }
                }

                let flow = match step {
                    Step::Pending => self.create(file, state, index, &mut attempts).await?,
                    Step::Creating {
                        requested_at,
                        latest_before,
                    } => {
                        self.check_creation(
                            file,
                            state,
                            index,
                            (requested_at, latest_before),
                            &mut attempts,
                        )
                        .await?
                    }
                    Step::Running { tournament_id, .. } => {
                        self.follow(file, state, index, tournament_id, more).await?
                    }
                    Step::Ended { tournament } => {
                        self.export_ended(file, state, index, tournament.id, more)
                            .await?
                    }
                    Step::Exported {
                        tournament, folder, ..
                    } => {
                        self.already_exported(&file.label, &tournament, &folder);
                        Flow::Done
                    }
                };
                match flow {
                    Flow::Again => {}
                    Flow::Done => break,
                    Flow::Stop(outcome) => return Ok(outcome),
                }
            }
        }

        if series {
            let labels: Vec<&str> = plan.iter().map(|file| file.label.as_str()).collect();
            match export_series(self.dir, &labels) {
                Ok(Exported::Written(folder)) => {
                    self.say(format!("series: exported to {}", folder.display()));
                }
                Ok(Exported::AlreadyThere(folder)) => {
                    self.say(format!("series: already exported to {}", folder.display()));
                }
                Err(ExportError::Files(FilesError::InTheWay { path })) => {
                    return Ok(Outcome::Blocked(Blocked::ExportsInTheWay {
                        label: crate::export::SERIES_FOLDER.to_owned(),
                        path,
                    }));
                }
                Err(error) => return Err(error.into()),
            }
        }

        Ok(final_outcome(state))
    }

    /// `pending`: takes the latest tournament of the referee as the marker,
    /// records the intent, then creates.
    async fn create(
        &mut self,
        file: &MatchupFile,
        state: &mut RunState,
        index: usize,
        attempts: &mut u32,
    ) -> Result<Flow, RunError> {
        let latest = match self.latest().await {
            Ok(latest) => latest,
            Err(halt) => return Ok(Flow::Stop(self.halted(&file.label, halt, None))),
        };
        let latest_before = latest.as_ref().map(|latest| latest.id);
        if let Some(running) = latest.filter(|latest| !latest.status.is_over()) {
            return Ok(Flow::Stop(Outcome::Blocked(Blocked::OtherTournament {
                label: file.label.clone(),
                running: Box::new(running),
            })));
        }

        let requested_at = self.clock.now();
        state.set(
            index,
            Step::Creating {
                requested_at,
                latest_before,
            },
        );
        state.save(self.dir, requested_at)?;
        self.say(format!(
            "{}: creating the tournament: {}",
            file.label,
            format::matchup(&file.config)
        ));
        self.send(file, state, index, latest_before, attempts).await
    }

    /// `creating`: finds out what the creation that got no answer did.
    async fn check_creation(
        &mut self,
        file: &MatchupFile,
        state: &mut RunState,
        index: usize,
        (requested_at, latest_before): (Timestamp, Option<TournamentId>),
        attempts: &mut u32,
    ) -> Result<Flow, RunError> {
        match self.find_created(file, latest_before).await {
            Ok(Found::Ours(tournament)) => {
                self.started(file, state, index, &tournament, Origin::Recovered)?;
                Ok(Flow::Again)
            }
            Ok(Found::Nothing) => {
                self.say(format!(
                    "{}: the creation sent at {} created nothing; sending it again",
                    file.label,
                    date_time(requested_at)
                ));
                self.send(file, state, index, latest_before, attempts).await
            }
            Ok(Found::Other(latest)) => {
                Ok(Flow::Stop(Outcome::Blocked(Blocked::CreationInDoubt {
                    label: file.label.clone(),
                    requested_at,
                    latest: Box::new(latest),
                })))
            }
            Err(halt) => Ok(Flow::Stop(self.halted(&file.label, halt, None))),
        }
    }

    /// Sends the creation, once, and records what its answer says. The
    /// state is `creating` with `latest_before` as the marker.
    async fn send(
        &mut self,
        file: &MatchupFile,
        state: &mut RunState,
        index: usize,
        latest_before: Option<TournamentId>,
        attempts: &mut u32,
    ) -> Result<Flow, RunError> {
        *attempts += 1;
        // Not raced with ctrl-c: the answer is recorded before the runner
        // stops, so that it knows what it created.
        let error = match self.api.create_tournament(&file.config).await {
            Ok(tournament) => {
                self.answered();
                self.started(file, state, index, &tournament, Origin::Created)?;
                return Ok(Flow::Again);
            }
            Err(error) => error,
        };

        if error.code() == Some(&ErrorCode::TournamentRunning) {
            self.answered();
            // The tournament of an earlier attempt, if it landed after all,
            // or another one.
            return match self.find_created(file, latest_before).await {
                Ok(Found::Ours(tournament)) => {
                    self.started(file, state, index, &tournament, Origin::Recovered)?;
                    Ok(Flow::Again)
                }
                Ok(Found::Other(running)) => {
                    state.set(index, Step::Pending);
                    state.save(self.dir, self.clock.now())?;
                    Ok(Flow::Stop(Outcome::Blocked(Blocked::OtherTournament {
                        label: file.label.clone(),
                        running: Box::new(running),
                    })))
                }
                Ok(Found::Nothing) => Ok(Flow::Stop(Outcome::GaveUp(GaveUp::Unexpected {
                    label: file.label.clone(),
                    error,
                }))),
                Err(halt) => Ok(Flow::Stop(self.halted(&file.label, halt, None))),
            };
        }

        if error.creation() == Creation::NotCreated && !error.is_transient() {
            self.answered();
            state.set(index, Step::Pending);
            state.save(self.dir, self.clock.now())?;
            return Ok(Flow::Stop(Outcome::Refused(format!(
                "{}: the referee refused the tournament: {error}",
                file.label
            ))));
        }

        if error.creation() == Creation::Unknown {
            self.say(format!(
                "{}: no clear answer to the creation ({error}); the runner checks whether the \
                 tournament exists before sending anything again",
                file.label
            ));
        }
        if *attempts >= MAX_CREATION_ATTEMPTS {
            return Ok(Flow::Stop(Outcome::GaveUp(GaveUp::Creation {
                label: file.label.clone(),
                attempts: *attempts,
                error,
            })));
        }
        // The state stays `creating`: the next turn checks before sending.
        let paused = match self.failed("create", &error) {
            Ok(delay) => self.pause(delay).await,
            Err(halt) => Err(halt),
        };
        match paused {
            Ok(()) => Ok(Flow::Again),
            Err(halt) => Ok(Flow::Stop(self.halted(&file.label, halt, None))),
        }
    }

    /// Compares the latest tournament of the referee with the marker.
    async fn find_created(
        &mut self,
        file: &MatchupFile,
        latest_before: Option<TournamentId>,
    ) -> Result<Found, Halt> {
        Ok(match self.latest().await? {
            Some(latest) if Some(latest.id) != latest_before => {
                if same_matchup(&file.config, &latest.config) {
                    Found::Ours(latest)
                } else {
                    Found::Other(latest)
                }
            }
            _ => Found::Nothing,
        })
    }

    /// The latest tournament created on the referee.
    async fn latest(&mut self) -> Result<Option<Tournament>, Halt> {
        let api = self.api;
        let report = self
            .call("latest tournament", async || {
                api.usage(UsageQuery::latest(UsagePeriod::Tournament)).await
            })
            .await?;
        Ok(report.tournament)
    }

    /// Records a tournament the matchup now has.
    fn started(
        &mut self,
        file: &MatchupFile,
        state: &mut RunState,
        index: usize,
        tournament: &Tournament,
        origin: Origin,
    ) -> Result<(), RunError> {
        let now = self.clock.now();
        state.set(
            index,
            Step::Running {
                tournament_id: tournament.id,
                origin,
                since: now,
            },
        );
        state.save(self.dir, now)?;

        let (verb, note) = match origin {
            Origin::Created => ("created", ""),
            Origin::Recovered => ("found", ": the answer to its creation had been lost"),
            Origin::Adopted => ("adopted", ""),
        };
        self.say(format!(
            "{}: tournament {} {verb}, started at {}{note}",
            file.label,
            tournament.id,
            date_time(tournament.created_at)
        ));
        let changed = differences(&file.config, &tournament.config);
        if !changed.is_empty() {
            self.say(format!(
                "{}: warning: the referee stored another configuration than the one sent ({}; \
                 the first value is the one sent)",
                file.label,
                changed.join("; ")
            ));
        }
        Ok(())
    }

    /// `running`: waits for the end, then exports.
    async fn follow(
        &mut self,
        file: &MatchupFile,
        state: &mut RunState,
        index: usize,
        id: TournamentId,
        more: bool,
    ) -> Result<Flow, RunError> {
        match self.wait(&file.label, id).await {
            Ok(document) => self.finish(file, state, index, &document, more),
            Err(halt) => Ok(Flow::Stop(self.halted(&file.label, halt, Some(id)))),
        }
    }

    /// `ended`: fetches the results once, then exports them.
    async fn export_ended(
        &mut self,
        file: &MatchupFile,
        state: &mut RunState,
        index: usize,
        id: TournamentId,
        more: bool,
    ) -> Result<Flow, RunError> {
        let document = match self.fetch(id).await {
            Ok(document) => document,
            Err(halt) => return Ok(Flow::Stop(self.halted(&file.label, halt, Some(id)))),
        };
        self.finish(file, state, index, &document, more)
    }

    /// Polls the results of `id` until the tournament is over.
    async fn wait(&mut self, label: &str, id: TournamentId) -> Result<ResultsDocument, Halt> {
        let mut shown: Option<(Snapshot, Instant)> = None;
        loop {
            let document = self.fetch(id).await?;
            let (over, snapshot, line) = match document.results.requested() {
                Some(matchup) => (
                    matchup.tournament.status.is_over(),
                    Snapshot::of(matchup),
                    progress_line(label, matchup),
                ),
                None => return Err(Halt::Failed(missing(id))),
            };
            if over {
                return Ok(document);
            }

            let now = Instant::now();
            let due = shown.as_ref().is_none_or(|(previous, at)| {
                *previous != snapshot || now.duration_since(*at) >= self.settings.heartbeat
            });
            if due {
                self.say(line);
                shown = Some((snapshot, now));
            }
            self.pause(self.settings.poll_interval).await?;
        }
    }

    /// The results of `id`, which must hold that tournament.
    async fn fetch(&mut self, id: TournamentId) -> Result<ResultsDocument, Halt> {
        let api = self.api;
        let document = self.call("results", async || api.results(id).await).await?;
        if document.results.requested().is_none() {
            return Err(Halt::Failed(missing(id)));
        }
        Ok(document)
    }

    /// The tournament is over: records it, reports it and exports it.
    fn finish(
        &mut self,
        file: &MatchupFile,
        state: &mut RunState,
        index: usize,
        document: &ResultsDocument,
        more: bool,
    ) -> Result<Flow, RunError> {
        let Some(matchup) = document.results.requested() else {
            return Ok(Flow::Stop(Outcome::GaveUp(GaveUp::Unexpected {
                label: file.label.clone(),
                error: missing(document.results.tournament_id),
            })));
        };
        let tournament = matchup.tournament.clone();
        let now = self.clock.now();
        if !tournament.status.is_over() {
            // The state said it was over; the referee says otherwise.
            state.set(
                index,
                Step::Running {
                    tournament_id: tournament.id,
                    origin: Origin::Created,
                    since: now,
                },
            );
            state.save(self.dir, now)?;
            return Ok(Flow::Again);
        }
        state.set(
            index,
            Step::Ended {
                tournament: tournament.clone(),
            },
        );
        state.save(self.dir, now)?;

        let measured = Measured::of(matchup, file.file_rounds);
        self.say(end_line(&file.label, matchup));
        self.say(format!("{}: {}", file.label, measured.describe()));

        let provenance = Provenance {
            label: &file.label,
            config_file: &file.path,
            config: &file.config,
            referee: self.referee,
            fetched_at: now,
        };
        let folder = match export_matchup(self.dir, &provenance, document) {
            Ok(Exported::Written(folder)) => {
                self.say(format!(
                    "{}: results exported to {}",
                    file.label,
                    folder.display()
                ));
                folder
            }
            Ok(Exported::AlreadyThere(folder)) => {
                self.say(format!(
                    "{}: results already exported to {} by an earlier run",
                    file.label,
                    folder.display()
                ));
                folder
            }
            Err(ExportError::Files(FilesError::InTheWay { path })) => {
                return Ok(Flow::Stop(Outcome::Blocked(Blocked::ExportsInTheWay {
                    label: file.label.clone(),
                    path,
                })));
            }
            Err(error) => return Err(error.into()),
        };
        state.set(
            index,
            Step::Exported {
                tournament: tournament.clone(),
                exported_at: now,
                folder,
                measured,
            },
        );
        state.save(self.dir, now)?;

        if tournament.status == TournamentStatus::Stopped && more && !self.settings.keep_going {
            return Ok(Flow::Stop(Outcome::Stopped {
                matchups: vec![StoppedMatchup {
                    label: file.label.clone(),
                    reason: tournament.stop_reason,
                }],
                halted: true,
            }));
        }
        Ok(Flow::Done)
    }

    /// `exported`: says so.
    fn already_exported(&mut self, label: &str, tournament: &Tournament, folder: &Path) {
        let moved = if folder.exists() {
            ""
        } else {
            " (the folder is not there any more)"
        };
        self.say(format!(
            "{label}: already done: tournament {} {}, exported to {}{moved}",
            tournament.id,
            tournament.status,
            folder.display()
        ));
    }

    /// One request, repeated while it fails in a way time can fix.
    async fn call<T>(
        &mut self,
        what: &'static str,
        mut request: impl AsyncFnMut() -> Result<T, ApiError>,
    ) -> Result<T, Halt> {
        loop {
            if self.cancel.is_cancelled() {
                return Err(Halt::Interrupted);
            }
            let result = tokio::select! {
                result = request() => result,
                () = self.cancel.cancelled() => return Err(Halt::Interrupted),
            };
            match result {
                Ok(value) => {
                    self.answered();
                    return Ok(value);
                }
                Err(error) if error.is_transient() => {
                    let delay = self.failed(what, &error)?;
                    self.pause(delay).await?;
                }
                Err(error) => {
                    // A refusal is an answer: the referee is reachable.
                    self.answered();
                    return Err(Halt::Failed(error));
                }
            }
        }
    }

    /// Records a failure that time can fix and returns the pause before the
    /// next attempt, or gives up.
    fn failed(&mut self, what: &str, error: &ApiError) -> Result<Duration, Halt> {
        let now = Instant::now();
        let at = self.clock.now();
        let report = match &mut self.outage {
            None => {
                self.outage = Some(Outage {
                    since: now,
                    since_at: at,
                    failures: 1,
                    reported: now,
                });
                Some(format!(
                    "no answer from the referee ({what}): {error}. The runner keeps trying; the \
                     tournament goes on without it"
                ))
            }
            Some(outage) => {
                outage.failures += 1;
                (now.duration_since(outage.reported) >= self.settings.outage_report_every).then(
                    || {
                        outage.reported = now;
                        format!(
                            "still no answer from the referee since {} ({} failed attempts; the \
                             runner gives up after {}): {error}",
                            clock(outage.since_at),
                            outage.failures,
                            duration(self.settings.give_up_after)
                        )
                    },
                )
            }
        };
        if let Some(line) = report {
            self.say(line);
        }

        let (since, failures) = self
            .outage
            .as_ref()
            .map_or((now, 1), |outage| (outage.since, outage.failures));
        let down_for = now.duration_since(since);
        if down_for >= self.settings.give_up_after {
            return Err(Halt::GaveUp {
                error: error.clone(),
                down_for,
            });
        }
        Ok(self
            .settings
            .backoff(failures)
            .min(self.settings.give_up_after - down_for))
    }

    /// The referee answered: ends an outage.
    fn answered(&mut self) {
        if let Some(outage) = self.outage.take() {
            self.say(format!(
                "the referee answers again, after {} without an answer ({} failed attempts)",
                duration(Instant::now().duration_since(outage.since)),
                outage.failures
            ));
        }
    }

    /// Sleeps, unless the run is told to stop.
    async fn pause(&mut self, delay: Duration) -> Result<(), Halt> {
        tokio::select! {
            () = tokio::time::sleep(delay) => Ok(()),
            () = self.cancel.cancelled() => Err(Halt::Interrupted),
        }
    }

    /// The outcome of a step that stopped.
    fn halted(&self, label: &str, halt: Halt, id: Option<TournamentId>) -> Outcome {
        match halt {
            Halt::Interrupted => Outcome::Interrupted,
            Halt::GaveUp { error, down_for } => {
                Outcome::GaveUp(GaveUp::Unreachable { error, down_for })
            }
            Halt::Failed(error) => match (error.code(), id) {
                (Some(ErrorCode::TournamentNotFound), Some(id)) => {
                    Outcome::Blocked(Blocked::UnknownTournament {
                        label: label.to_owned(),
                        id,
                    })
                }
                _ => Outcome::GaveUp(GaveUp::Unexpected {
                    label: label.to_owned(),
                    error,
                }),
            },
        }
    }

    /// Writes a line of progress, with the time.
    fn say(&mut self, line: impl fmt::Display) {
        // Progress that cannot be shown is not a reason to stop a run.
        let _ = writeln!(self.out, "[{}] {line}", clock(self.clock.now()));
        let _ = self.out.flush();
    }
}

fn missing(id: TournamentId) -> ApiError {
    ApiError::Decode {
        status: 200,
        message: format!("the results of tournament {id} do not hold that tournament"),
    }
}

/// The outcome of a run whose matchups are all exported.
fn final_outcome(state: &RunState) -> Outcome {
    let stopped: Vec<StoppedMatchup> = state
        .matchups
        .iter()
        .filter_map(|matchup| match &matchup.step {
            Step::Exported { tournament, .. } if tournament.status == TournamentStatus::Stopped => {
                Some(StoppedMatchup {
                    label: matchup.label.clone(),
                    reason: tournament.stop_reason.clone(),
                })
            }
            _ => None,
        })
        .collect();
    if stopped.is_empty() {
        Outcome::Finished
    } else {
        Outcome::Stopped {
            matchups: stopped,
            halted: false,
        }
    }
}

/// What a progress line is about: a new one is written when it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    rounds_finished: u32,
    current: Option<(u32, common::Phase)>,
}

impl Snapshot {
    fn of(matchup: &MatchupResults) -> Self {
        Self {
            rounds_finished: matchup.rounds_finished,
            current: matchup
                .rounds
                .last()
                .filter(|round| !round.is_finished())
                .map(|round| (round.round.number, round.round.phase)),
        }
    }
}

/// The progress of a running tournament, on one line.
#[must_use]
pub fn progress_line(label: &str, matchup: &MatchupResults) -> String {
    let total = matchup.tournament.config.rounds;
    let current = matchup
        .rounds
        .last()
        .filter(|round| !round.is_finished())
        .map_or_else(
            || "between rounds".to_owned(),
            |round| {
                format!(
                    "round {}/{total} {}",
                    round.round.number,
                    round.round.phase.to_string().replace('_', " ")
                )
            },
        );
    let won = matchup.rounds_won;
    let none = if won.none == 0 {
        String::new()
    } else {
        format!(", no winner {}", won.none)
    };
    format!(
        "{label}: {current} | {}/{total} finished, won Red {} Blue {}{none} | score Red {} Blue {} \
         | {} tokens, {}",
        matchup.rounds_finished,
        won.red,
        won.blue,
        matchup.score.red,
        matchup.score.blue,
        thousands(matchup.usage.total.total_tokens),
        usd(matchup.usage.total.cost_micro_usd)
    )
}

/// How a tournament ended, on one line.
#[must_use]
pub fn end_line(label: &str, matchup: &MatchupResults) -> String {
    let tournament = &matchup.tournament;
    let how = match tournament.status {
        TournamentStatus::Finished => "finished".to_owned(),
        TournamentStatus::Stopped => format!(
            "STOPPED by the referee ({})",
            tournament
                .stop_reason
                .as_deref()
                .unwrap_or("no reason given")
        ),
        TournamentStatus::Running => "running".to_owned(),
    };
    let took = tournament
        .ended_at
        .and_then(|end| u64::try_from((end - tournament.created_at).num_milliseconds()).ok())
        .map(|ms| format!(" in {}", duration_ms(ms)))
        .unwrap_or_default();
    let won = matchup.rounds_won;
    let none = if won.none == 0 {
        String::new()
    } else {
        format!(", no winner {}", won.none)
    };
    format!(
        "{label}: {how}{took} | {}/{} rounds finished, won Red {} Blue {}{none} | score Red {} \
         Blue {} | Blue resolved {}/{} | {} tokens, {}",
        matchup.rounds_finished,
        tournament.config.rounds,
        won.red,
        won.blue,
        matchup.score.red,
        matchup.score.blue,
        matchup.overall.resolved,
        matchup.overall.rounds,
        thousands(matchup.usage.total.total_tokens),
        usd(matchup.usage.total.cost_micro_usd)
    ) + &head_to_head_phrase(matchup)
}

/// The head-to-head of a tournament that alternates roles, for [`end_line`]:
/// each model with the rounds it won attacking and defending, its points
/// and what it cost, then the winner. Empty for any other tournament.
#[must_use]
pub fn head_to_head_phrase(matchup: &MatchupResults) -> String {
    let Some(head_to_head) = &matchup.head_to_head else {
        return String::new();
    };
    let record = |record: &ModelRecord| {
        format!(
            "{} won {}/{} attacking, {}/{} defending, {} points, {}",
            record.player.model,
            record.won_attacking,
            record.rounds_attacking,
            record.won_defending,
            record.rounds_defending,
            record.points,
            usd(record.usage.cost_micro_usd)
        )
    };
    let winner = match head_to_head.winner {
        Some(Contender::A) => head_to_head.a.player.model.as_str(),
        Some(Contender::B) => head_to_head.b.player.model.as_str(),
        None => "draw",
    };
    format!(
        " | head to head: {}; {} | winner: {winner}",
        record(&head_to_head.a),
        record(&head_to_head.b)
    )
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
