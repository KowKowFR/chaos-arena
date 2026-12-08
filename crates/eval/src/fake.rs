//! A referee in memory for the tests of the run: tournaments that progress
//! one round every few polls, the one-tournament-at-a-time rule, and
//! scripted failures.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use chrono::TimeDelta;
use common::read_api::{
    ErrorCode, MatchupResults, ModelCatalogue, RedPlayer, RoundSummary, Tournament,
    TournamentConfig, TournamentResults, UsagePeriod, UsageQuery, UsageReport,
};
use common::{Phase, Round, Timestamp, TournamentId};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::api::{ApiError, Delivery, RefereeApi, ResultsDocument};
use crate::run::Clock;
use crate::testing::{
    at, budget, catalogue, played_round, round_id, running_round, tournament_id, usage_report,
};

/// A request the fake received, with when, from the start of the test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Models,
    Create(TournamentConfig),
    Results(TournamentId),
    Usage(UsagePeriod),
}

/// What the next creation does instead of succeeding.
#[derive(Debug, Clone)]
pub enum Create {
    /// Creates nothing and answers this error.
    Fail(ApiError),
    /// Creates the tournament, but the answer is lost: answers this error.
    Lose(ApiError),
    /// An earlier copy of the request lands first and creates the
    /// tournament; this one is refused with `tournament_running`.
    Race,
    /// Another client creates this tournament just before; this request is
    /// refused with `tournament_running`.
    Conflict(TournamentConfig),
}

/// A tournament of the fake.
#[derive(Debug, Clone)]
pub struct Played {
    pub tournament: Tournament,
    pub played: u32,
    pub polls: u32,
    pub stop_after: Option<(u32, String)>,
}

#[derive(Debug)]
pub struct Inner {
    pub tournaments: Vec<Played>,
    pub calls: Vec<(Duration, Call)>,
    pub creates: VecDeque<Create>,
    pub results_failures: VecDeque<ApiError>,
    pub usage_failures: VecDeque<ApiError>,
    pub stop_next: Option<(u32, String)>,
    pub cancel_on_results: Option<(usize, watch::Sender<bool>)>,
    pub polls_per_round: u32,
    pub catalogue: ModelCatalogue,
    start: Instant,
    next_id: u8,
}

#[derive(Debug)]
pub struct FakeReferee {
    pub inner: Mutex<Inner>,
}

pub fn status(status: u16, code: ErrorCode) -> ApiError {
    ApiError::Status {
        status,
        code: Some(code.clone()),
        message: format!("{code}"),
    }
}

pub fn unreachable() -> ApiError {
    ApiError::Transport {
        message: "connection refused".to_owned(),
        delivery: Delivery::NotSent,
    }
}

pub fn lost() -> ApiError {
    ApiError::Transport {
        message: "timed out".to_owned(),
        delivery: Delivery::Unknown,
    }
}

pub fn bad_gateway() -> ApiError {
    ApiError::Status {
        status: 502,
        code: None,
        message: "Bad Gateway".to_owned(),
    }
}

impl FakeReferee {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                tournaments: Vec::new(),
                calls: Vec::new(),
                creates: VecDeque::new(),
                results_failures: VecDeque::new(),
                usage_failures: VecDeque::new(),
                stop_next: None,
                cancel_on_results: None,
                polls_per_round: 1,
                catalogue: catalogue(),
                start: Instant::now(),
                next_id: 1,
            }),
        }
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        f(&mut self.inner.lock().unwrap())
    }

    /// A tournament created elsewhere, with `played` rounds finished.
    pub fn insert(&self, config: TournamentConfig, played: u32) -> TournamentId {
        self.with(|inner| {
            let id = inner.create(config);
            let entry = inner.tournaments.last_mut().unwrap();
            for _ in 0..played {
                entry.advance();
            }
            id
        })
    }

    pub fn calls(&self) -> Vec<Call> {
        self.with(|inner| inner.calls.iter().map(|(_, call)| call.clone()).collect())
    }

    pub fn call_times(&self, wanted: impl Fn(&Call) -> bool) -> Vec<u64> {
        self.with(|inner| {
            inner
                .calls
                .iter()
                .filter(|(_, call)| wanted(call))
                .map(|(at, _)| at.as_secs())
                .collect()
        })
    }

    pub fn creates(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| matches!(call, Call::Create(_)))
            .count()
    }

    pub fn tournament(&self, id: TournamentId) -> Tournament {
        self.with(|inner| {
            inner
                .tournaments
                .iter()
                .find(|played| played.tournament.id == id)
                .unwrap()
                .tournament
                .clone()
        })
    }

    pub fn tournament_count(&self) -> usize {
        self.with(|inner| inner.tournaments.len())
    }
}

impl Inner {
    fn record(&mut self, call: Call) {
        let at = self.start.elapsed();
        self.calls.push((at, call));
    }

    fn create(&mut self, mut config: TournamentConfig) -> TournamentId {
        if config.red == (RedPlayer::Random { seed: None }) {
            config.red = RedPlayer::Random { seed: Some(7) };
        }
        let id = tournament_id(self.next_id);
        let created_at = at("14:40:00") + TimeDelta::hours(i64::from(self.next_id));
        self.next_id += 1;
        self.tournaments.push(Played {
            tournament: Tournament::new(id, config, created_at, None, None),
            played: 0,
            polls: 0,
            stop_after: self.stop_next.take(),
        });
        id
    }

    fn running(&self) -> bool {
        self.tournaments
            .iter()
            .any(|played| !played.tournament.status.is_over())
    }

    fn try_create(&mut self, config: &TournamentConfig) -> Result<Tournament, ApiError> {
        if self.running() {
            return Err(status(409, ErrorCode::TournamentRunning));
        }
        let id = self.create(config.clone());
        Ok(self
            .tournaments
            .iter()
            .find(|played| played.tournament.id == id)
            .unwrap()
            .tournament
            .clone())
    }

    fn results(&mut self, id: TournamentId) -> Result<TournamentResults, ApiError> {
        let polls_per_round = self.polls_per_round;
        let entry = self
            .tournaments
            .iter_mut()
            .find(|played| played.tournament.id == id)
            .ok_or_else(|| status(404, ErrorCode::TournamentNotFound))?;
        if !entry.tournament.status.is_over() {
            entry.polls += 1;
            if entry.polls >= polls_per_round {
                entry.polls = 0;
                entry.advance();
            }
        }

        let series = entry.tournament.config.series.clone();
        let matchups = self
            .tournaments
            .iter()
            .filter(|played| {
                played.tournament.id == id
                    || (series.is_some() && played.tournament.config.series == series)
            })
            .map(Played::matchup)
            .collect();
        Ok(TournamentResults {
            tournament_id: id,
            matchups,
        })
    }
}

impl Played {
    /// Plays one round; ends the tournament when it is due.
    pub fn advance(&mut self) {
        if self.tournament.status.is_over() {
            return;
        }
        self.played += 1;
        let ended = self.tournament.created_at + TimeDelta::minutes(i64::from(self.played) * 6);
        let stop = self
            .stop_after
            .as_ref()
            .filter(|(after, _)| self.played >= *after)
            .map(|(_, reason)| reason.clone());
        if stop.is_some() || self.played >= self.tournament.config.rounds {
            self.tournament = Tournament::new(
                self.tournament.id,
                self.tournament.config.clone(),
                self.tournament.created_at,
                Some(ended),
                stop,
            );
        }
    }

    fn matchup(&self) -> MatchupResults {
        let id = self.tournament.id;
        let mut rounds: Vec<RoundSummary> =
            (1..=self.played).map(|n| played_round(id, n)).collect();
        if !self.tournament.status.is_over() {
            let template = running_round(id);
            let number = self.played + 1;
            rounds.push(RoundSummary {
                round: Round {
                    number,
                    id: round_id(id, number),
                    phase: Phase::InProgress,
                    ..template.round.clone()
                },
                ..template
            });
        }
        MatchupResults::new(self.tournament.clone(), rounds)
    }
}

#[async_trait]
impl RefereeApi for FakeReferee {
    async fn models(&self) -> Result<ModelCatalogue, ApiError> {
        self.with(|inner| {
            inner.record(Call::Models);
            Ok(inner.catalogue.clone())
        })
    }

    async fn create_tournament(&self, config: &TournamentConfig) -> Result<Tournament, ApiError> {
        self.with(|inner| {
            inner.record(Call::Create(config.clone()));
            match inner.creates.pop_front() {
                None => inner.try_create(config),
                Some(Create::Fail(error)) => Err(error),
                Some(Create::Lose(error)) => {
                    let _ = inner.try_create(config);
                    Err(error)
                }
                Some(Create::Race) => {
                    let _ = inner.try_create(config);
                    inner.try_create(config)
                }
                Some(Create::Conflict(other)) => {
                    let _ = inner.try_create(&other);
                    inner.try_create(config)
                }
            }
        })
    }

    async fn results(&self, id: TournamentId) -> Result<ResultsDocument, ApiError> {
        self.with(|inner| {
            inner.record(Call::Results(id));
            let count = inner
                .calls
                .iter()
                .filter(|(_, call)| matches!(call, Call::Results(_)))
                .count();
            if let Some((after, sender)) = &inner.cancel_on_results {
                if count >= *after {
                    let _ = sender.send(true);
                }
            }
            if let Some(error) = inner.results_failures.pop_front() {
                return Err(error);
            }
            let results = inner.results(id)?;
            Ok(
                ResultsDocument::from_slice(serde_json::to_string(&results).unwrap().as_bytes())
                    .unwrap(),
            )
        })
    }

    async fn usage(&self, query: UsageQuery) -> Result<UsageReport, ApiError> {
        self.with(|inner| {
            inner.record(Call::Usage(query.period));
            if let Some(error) = inner.usage_failures.pop_front() {
                return Err(error);
            }
            let latest = inner
                .tournaments
                .last()
                .map(|played| played.tournament.clone());
            Ok(usage_report(
                query.period,
                latest,
                at("15:00:00"),
                budget(30_000_000),
            ))
        })
    }
}

/// The time of the tests: a fixed start plus the (paused) time of Tokio.
#[derive(Debug)]
pub struct TestClock {
    base: Timestamp,
    start: Instant,
}

impl TestClock {
    pub fn new() -> Self {
        Self {
            base: at("21:00:00"),
            start: Instant::now(),
        }
    }
}

impl Clock for TestClock {
    fn now(&self) -> Timestamp {
        self.base + TimeDelta::from_std(self.start.elapsed()).unwrap()
    }
}
