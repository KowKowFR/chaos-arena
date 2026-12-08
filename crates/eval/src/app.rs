//! What the commands do between the command line and the engine: read and
//! check the files, open the output directory, take the corrections of the
//! operator into account, check the configuration against the referee, show
//! the plan and its estimates, ask before creating anything, and sum up at
//! the end.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use common::read_api::{UsagePeriod, UsageQuery};
use common::TournamentId;

use crate::api::RefereeApi;
use crate::config::{self, check_labels, check_series, differences, MatchupFile, Overrides};
use crate::cost::{budget_lines, estimate_phrase, extrapolate, PlanEstimate};
use crate::files::{FilesError, OutputDir};
use crate::format::{self, date_time, duration_ms, usd};
use crate::run::{Blocked, Cancel, Clock, Engine, GaveUp, Outcome, RunError, Settings};
use crate::state::{Origin, RunState, StateError, Step, STATE_FILE};

/// `--adopt LABEL=ID`: the tournament of a matchup, given by a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptArg {
    /// The matchup.
    pub label: String,
    /// Its tournament.
    pub id: TournamentId,
}

impl FromStr for AdoptArg {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (label, id) = text
            .split_once('=')
            .ok_or_else(|| format!("`{text}` is not LABEL=TOURNAMENT_ID"))?;
        let id = id
            .trim()
            .parse()
            .map_err(|error| format!("`{id}` is not a tournament id: {error}"))?;
        Ok(Self {
            label: label.trim().to_owned(),
            id,
        })
    }
}

/// What a `run` or a `series` command asks for.
#[derive(Debug, Clone)]
pub struct Options {
    /// The configuration files, in the order to play them.
    pub configs: Vec<PathBuf>,
    /// Whether the files are the matchups of one series.
    pub series: bool,
    /// The output directory.
    pub out: PathBuf,
    /// The address of the referee, as the client uses it.
    pub referee: String,
    /// What the command line changes in the files.
    pub overrides: Overrides,
    /// Check and estimate only.
    pub dry_run: bool,
    /// Start without a question.
    pub yes: bool,
    /// Tournaments given by the operator.
    pub adopt: Vec<AdoptArg>,
    /// Matchups whose state the operator discards.
    pub forget: Vec<String>,
    /// How the engine waits.
    pub settings: Settings,
}

/// Where [`prepare`] left a command.
#[derive(Debug)]
pub enum Prepared {
    /// Nothing to run: the command is over.
    Done(Outcome),
    /// The run can start.
    Ready(Box<Ready>),
}

/// A run, checked and recorded, ready to be played.
#[derive(Debug)]
pub struct Ready {
    plan: Vec<MatchupFile>,
    state: RunState,
    dir: OutputDir,
    series: bool,
    referee: String,
    settings: Settings,
}

/// Prepares a `run` or a `series` command; see the module documentation.
/// `confirm` asks the operator a question and answers `None` when nobody
/// can answer.
///
/// # Errors
///
/// [`RunError`] when the output directory cannot be read or written.
pub async fn prepare(
    options: &Options,
    api: &dyn RefereeApi,
    clock: &dyn Clock,
    out: &mut dyn Write,
    confirm: &mut dyn FnMut(&str) -> Option<bool>,
) -> Result<Prepared, RunError> {
    let refused = |message: String| Ok(Prepared::Done(Outcome::Refused(message)));

    // The files, strictly, with the options applied.
    let mut plan = Vec::with_capacity(options.configs.len());
    for path in &options.configs {
        let file = match config::load(path) {
            Ok(file) => file,
            Err(error) => return refused(error.to_string()),
        };
        match config::apply(file, &options.overrides) {
            Ok(file) => plan.push(file),
            Err(error) => return refused(error.to_string()),
        }
    }
    let series = if options.series {
        match check_series(&plan) {
            Ok(series) => Some(series),
            Err(error) => return refused(error.to_string()),
        }
    } else {
        if let Err(error) = check_labels(&plan) {
            return refused(error.to_string());
        }
        None
    };

    // The output directory, and what an earlier run left in it.
    let dir = if options.dry_run {
        None
    } else {
        match OutputDir::open(&options.out) {
            Ok(dir) => Some(dir),
            Err(FilesError::Locked { path }) => {
                return Ok(Prepared::Done(Outcome::Blocked(Blocked::Locked { path })))
            }
            Err(error) => return Err(StateError::Files(error).into()),
        }
    };
    let earlier = RunState::load(&options.out)?;
    let resumed = earlier.as_ref().map(|state| state.started_at);
    let mut state = match earlier {
        Some(state) => {
            if let Err(error) = state.check_plan(&plan, &options.out) {
                return refused(error.to_string());
            }
            state
        }
        None => RunState::new(&plan, &options.referee, clock.now()),
    };
    if state.referee != options.referee {
        say(
            out,
            &format!(
                "Note: the run was started against {}; it goes on against {}",
                state.referee, options.referee
            ),
        );
        state.referee.clone_from(&options.referee);
    }

    // The corrections of the operator.
    for label in &options.forget {
        if let Err(message) = forget(&mut state, label, out) {
            return refused(message);
        }
    }
    for adopt in &options.adopt {
        if let Err(outcome) = adopt_tournament(&mut state, &plan, adopt, api, clock, out).await {
            return Ok(Prepared::Done(outcome));
        }
    }

    // What the referee can play.
    let to_create: Vec<usize> = (0..plan.len())
        .filter(|index| state.step(*index).is_some_and(Step::needs_creation))
        .collect();
    let catalogue = if to_create.is_empty() && !options.dry_run {
        None
    } else {
        match api.models().await {
            Ok(catalogue) => Some(catalogue),
            Err(error) => {
                return Ok(Prepared::Done(Outcome::GaveUp(GaveUp::NoReferee {
                    referee: options.referee.clone(),
                    error,
                })))
            }
        }
    };
    if let Some(catalogue) = &catalogue {
        let problems: Vec<String> = to_create
            .iter()
            .flat_map(|index| {
                let file = &plan[*index];
                catalogue
                    .problems(&file.config)
                    .into_iter()
                    .map(move |problem| format!("{}: {problem}", file.label))
            })
            .collect();
        if !problems.is_empty() {
            return refused(format!(
                "the referee cannot play this configuration:\n  {}",
                problems.join("\n  ")
            ));
        }
    }

    // The plan.
    say(out, &format!("Referee: {}", options.referee));
    let resumed_note = resumed
        .map(|at| format!(" (resuming the run started {})", date_time(at)))
        .unwrap_or_default();
    say(
        out,
        &format!("Output: {}{resumed_note}", options.out.display()),
    );
    if let Some(series) = &series {
        say(out, &format!("Series: {series}, {} matchups", plan.len()));
    }
    for (index, file) in plan.iter().enumerate() {
        say(
            out,
            &format!("  {}: {}", file.label, format::matchup(&file.config)),
        );
        if file.is_shortened() {
            say(
                out,
                &format!(
                    "    shortened by --rounds: the file plays {} rounds",
                    file.file_rounds
                ),
            );
        }
        let Some(step) = state.step(index) else {
            continue;
        };
        if !matches!(step, Step::Pending) {
            // A creation in doubt is said as such: it is checked first.
            say(out, &format!("    {}", step.describe()));
        }
        if let (true, Some(catalogue)) = (step.needs_creation(), &catalogue) {
            say(
                out,
                &format!(
                    "    to create; estimate of the referee: {}",
                    estimate_phrase(catalogue, &file.config)
                ),
            );
        }
    }

    let mut planned = None;
    let mut full = None;
    if let Some(catalogue) = &catalogue {
        if !to_create.is_empty() {
            let estimate = PlanEstimate::of(catalogue, to_create.iter().map(|index| &plan[*index]));
            let duration = estimate
                .duration_ms
                .map_or_else(|| "no duration estimate".to_owned(), duration_ms);
            let credits = estimate
                .credits_micro_usd
                .map_or_else(|| "no credit estimate".to_owned(), usd);
            say(
                out,
                &format!(
                    "To create: {} tournament(s), about {duration}, about {credits} of credits",
                    to_create.len()
                ),
            );
            planned = estimate.credits_micro_usd;
            full = estimate.full_credits_micro_usd.flatten();
        }
    }
    match api.usage(UsageQuery::latest(UsagePeriod::Month)).await {
        Ok(report) => {
            for line in budget_lines(&report.budget, planned, "This run (estimate)") {
                say(out, &line);
            }
            if let Some(full) = full {
                for line in budget_lines(
                    &report.budget,
                    Some(full),
                    "Full tournaments of the files (estimate)",
                )
                .into_iter()
                .skip(1)
                {
                    say(out, &line);
                }
            }
        }
        Err(error) => say(out, &format!("Credits this month: unknown ({error})")),
    }

    if options.dry_run {
        return Ok(Prepared::Done(Outcome::Checked));
    }
    if !to_create.is_empty() && !options.yes {
        let question = format!(
            "Create {} tournament(s) on {}?",
            to_create.len(),
            options.referee
        );
        match confirm(&question) {
            Some(true) => {}
            Some(false) => return refused("Not started.".to_owned()),
            None => {
                return refused(
                    "Not started: there is no terminal to ask for a confirmation; pass --yes to \
                     start without a question."
                        .to_owned(),
                )
            }
        }
    }

    let Some(dir) = dir else {
        return Ok(Prepared::Done(Outcome::Checked));
    };
    state.save(dir.path(), clock.now())?;
    say(out, "");
    Ok(Prepared::Ready(Box::new(Ready {
        plan,
        state,
        dir,
        series: options.series,
        referee: options.referee.clone(),
        settings: options.settings,
    })))
}

impl Ready {
    /// Plays the run, then sums it up.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the output directory refuses a write.
    pub async fn run(
        mut self,
        api: &dyn RefereeApi,
        clock: &dyn Clock,
        out: &mut dyn Write,
        cancel: Cancel,
    ) -> Result<Outcome, RunError> {
        let outcome = {
            let mut engine = Engine::new(
                api,
                clock,
                &mut *out,
                self.dir.path(),
                &self.referee,
                self.settings,
                cancel,
            );
            engine.run(&self.plan, &mut self.state, self.series).await?
        };
        if matches!(outcome, Outcome::Finished | Outcome::Stopped { .. }) {
            summary(&self.plan, &self.state, api, out).await;
        }
        Ok(outcome)
    }
}

/// `--forget LABEL`.
fn forget(state: &mut RunState, label: &str, out: &mut dyn Write) -> Result<(), String> {
    let index = state.position(label).map_err(|error| error.to_string())?;
    let Some(step) = state.step(index) else {
        return Ok(());
    };
    match step {
        Step::Pending => Ok(()),
        Step::Ended { .. } | Step::Exported { .. } => Err(format!(
            "{label} cannot be forgotten: its tournament is over ({}). To play it again, use \
             another output directory",
            step.describe()
        )),
        Step::Creating { .. } | Step::Running { .. } => {
            say(
                out,
                &format!(
                    "{label}: forgotten ({}); it will be created again",
                    step.describe()
                ),
            );
            state.set(index, Step::Pending);
            Ok(())
        }
    }
}

/// `--adopt LABEL=ID`: checks that the tournament is the matchup, then
/// records it.
async fn adopt_tournament(
    state: &mut RunState,
    plan: &[MatchupFile],
    adopt: &AdoptArg,
    api: &dyn RefereeApi,
    clock: &dyn Clock,
    out: &mut dyn Write,
) -> Result<(), Outcome> {
    let (label, id) = (adopt.label.as_str(), adopt.id);
    let index = state
        .position(label)
        .map_err(|error| Outcome::Refused(error.to_string()))?;
    if let Some(current) = state.step(index).and_then(Step::tournament_id) {
        if current == id {
            return Ok(());
        }
        if !state
            .step(index)
            .is_some_and(|step| matches!(step, Step::Running { .. }))
        {
            return Err(Outcome::Refused(format!(
                "{label} already has tournament {current}, which is over: it cannot adopt {id}"
            )));
        }
    }

    let document = api.results(id).await.map_err(|error| {
        Outcome::Refused(format!("cannot adopt tournament {id} for {label}: {error}"))
    })?;
    let Some(matchup) = document.results.requested() else {
        return Err(Outcome::Refused(format!(
            "cannot adopt tournament {id} for {label}: its results do not hold it"
        )));
    };
    let Some(file) = plan.get(index) else {
        return Ok(());
    };
    let changed = differences(&file.config, &matchup.tournament.config);
    if !changed.is_empty() {
        return Err(Outcome::Refused(format!(
            "tournament {id} is not {label}: {} (the first value is the configuration of {label})",
            changed.join("; ")
        )));
    }

    let tournament = matchup.tournament.clone();
    say(
        out,
        &format!(
            "{label}: adopts tournament {id} ({}, created {})",
            tournament.status,
            date_time(tournament.created_at)
        ),
    );
    state.set(
        index,
        if tournament.status.is_over() {
            Step::Ended { tournament }
        } else {
            Step::Running {
                tournament_id: id,
                origin: Origin::Adopted,
                since: clock.now(),
            }
        },
    );
    Ok(())
}

/// The summary of a run whose matchups are exported.
async fn summary(
    plan: &[MatchupFile],
    state: &RunState,
    api: &dyn RefereeApi,
    out: &mut dyn Write,
) {
    say(out, "");
    say(out, "Summary");
    let mut used = 0u64;
    let mut full = Some(0u64);
    let mut shortened = false;
    for (file, matchup) in plan.iter().zip(&state.matchups) {
        let Step::Exported {
            tournament,
            measured,
            folder,
            ..
        } = &matchup.step
        else {
            continue;
        };
        let reason = tournament
            .stop_reason
            .as_ref()
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default();
        say(
            out,
            &format!(
                "  {}: {}{reason}, {}; exported to {}",
                file.label,
                tournament.status,
                measured.describe(),
                folder.display()
            ),
        );
        used = used.saturating_add(measured.credits_micro_usd);
        full = full
            .zip(extrapolate(
                measured.credits_micro_usd,
                measured.rounds,
                file.file_rounds,
            ))
            .map(|(total, more)| total.saturating_add(more));
        shortened |= file.is_shortened();
    }
    say(out, &format!("  Credits used by this run: {}", usd(used)));
    let planned = if shortened { full } else { None };
    if shortened {
        let full = full.map_or_else(|| "unknown".to_owned(), usd);
        say(
            out,
            &format!("  Full tournaments of the files at the measured pace: {full}"),
        );
    }
    match api.usage(UsageQuery::latest(UsagePeriod::Month)).await {
        Ok(report) => {
            for line in budget_lines(
                &report.budget,
                planned,
                "Full run (extrapolated from the rounds played)",
            ) {
                say(out, &format!("  {line}"));
            }
        }
        Err(error) => say(out, &format!("  Credits this month: unknown ({error})")),
    }
}

/// `status`: what the state file of `dir` says, without the referee.
///
/// # Errors
///
/// [`RunError`] when the state file cannot be read.
pub fn status(dir: &Path, out: &mut dyn Write) -> Result<bool, RunError> {
    let Some(state) = RunState::load(dir)? else {
        say(
            out,
            &format!("No run in {}: there is no {STATE_FILE}.", dir.display()),
        );
        return Ok(false);
    };
    say(
        out,
        &format!(
            "Run in {}: started {} against {}, state written {} by eval {}",
            dir.display(),
            date_time(state.started_at),
            state.referee,
            date_time(state.updated_at),
            state.runner_version
        ),
    );
    for matchup in &state.matchups {
        say(
            out,
            &format!("  {}: {}", matchup.label, format::matchup(&matchup.config)),
        );
        say(out, &format!("    {}", matchup.step.describe()));
        if let Step::Exported { measured, .. } = &matchup.step {
            say(out, &format!("    {}", measured.describe()));
        }
    }
    Ok(true)
}

fn say(out: &mut dyn Write, line: &str) {
    let _ = writeln!(out, "{line}");
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use common::read_api::{AiPlayer, BluePlayer, TournamentConfig, UsagePeriod};

    use super::{prepare, status, AdoptArg, Options, Prepared};
    use crate::config::Overrides;
    use crate::fake::{Call, FakeReferee, TestClock};
    use crate::files::OutputDir;
    use crate::run::{Blocked, Cancel, Outcome, Settings};
    use crate::state::{Origin, RunState, Step, STATE_FILE};
    use crate::testing::{ai_vs_ai, ai_vs_runbook, at, toml_of, TempDir};

    struct Setup {
        temp: TempDir,
        fake: FakeReferee,
        clock: TestClock,
        out: Vec<u8>,
    }

    impl Setup {
        fn new(name: &str) -> Self {
            Self {
                temp: TempDir::new(name),
                fake: FakeReferee::new(),
                clock: TestClock::new(),
                out: Vec::new(),
            }
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.temp.path().join(name);
            fs::write(&path, text).unwrap();
            path
        }

        fn out_dir(&self) -> PathBuf {
            self.temp.path().join("run")
        }

        fn options(&self, configs: Vec<PathBuf>) -> Options {
            Options {
                series: configs.len() > 1,
                configs,
                out: self.out_dir(),
                referee: "http://referee/".to_owned(),
                overrides: Overrides::default(),
                dry_run: false,
                yes: true,
                adopt: Vec::new(),
                forget: Vec::new(),
                settings: Settings::default(),
            }
        }

        fn two_matchups(&self) -> Vec<PathBuf> {
            vec![
                self.write("1-ai.toml", &toml_of(&ai_vs_ai())),
                self.write("2-runbook.toml", &toml_of(&ai_vs_runbook())),
            ]
        }

        async fn prepare_with(&mut self, options: &Options, answer: Option<bool>) -> Prepared {
            let mut asked = |_: &str| answer;
            prepare(options, &self.fake, &self.clock, &mut self.out, &mut asked)
                .await
                .unwrap()
        }

        fn output(&self) -> String {
            String::from_utf8(self.out.clone()).unwrap()
        }
    }

    fn done(prepared: Prepared) -> Outcome {
        match prepared {
            Prepared::Done(outcome) => outcome,
            Prepared::Ready(_) => panic!("the run was ready"),
        }
    }

    fn refused(prepared: Prepared) -> String {
        match done(prepared) {
            Outcome::Refused(message) => message,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_dry_run_checks_and_estimates_without_creating_anything() {
        let mut setup = Setup::new("app-dry-run");
        let options = Options {
            dry_run: true,
            ..setup.options(setup.two_matchups())
        };

        let outcome = done(setup.prepare_with(&options, None).await);

        assert_eq!(outcome, Outcome::Checked);
        assert_eq!(
            setup.fake.calls(),
            [Call::Models, Call::Usage(UsagePeriod::Month)]
        );
        assert!(!setup.out_dir().exists());
        let output = setup.output();
        for expected in [
            "Referee: http://referee/",
            "Series: december-eval, 2 matchups",
            "  1-ai: Red claude-sonnet-5-5 (API credits) vs Blue claude-opus-5-5 (API credits), 20 rounds",
            "    to create; estimate of the referee: about 2h 00m, about $10.20 of credits",
            "To create: 2 tournament(s), about 4h 00m, about $11.80 of credits",
            "Credits this month: $30.00 used of $100.00 included",
            "This run (estimate): $11.80 -> $41.80 of $100.00 used, fits: $58.20 would remain",
        ] {
            assert!(output.contains(expected), "{expected}\n{output}");
        }
    }

    #[tokio::test]
    async fn the_cost_dry_run_shows_the_full_tournaments_too() {
        let mut setup = Setup::new("app-cost-dry-run");
        let options = Options {
            dry_run: true,
            overrides: Overrides {
                rounds: Some(3),
                series: Some("december-eval-dry-run".to_owned()),
            },
            ..setup.options(setup.two_matchups())
        };

        assert_eq!(
            done(setup.prepare_with(&options, None).await),
            Outcome::Checked
        );

        let output = setup.output();
        for expected in [
            "Series: december-eval-dry-run, 2 matchups",
            "    shortened by --rounds: the file plays 20 rounds",
            "To create: 2 tournament(s), about 36m 00s, about $1.77 of credits",
            "This run (estimate): $1.77 -> $31.77 of $100.00 used",
            "Full tournaments of the files (estimate): $11.80 -> $41.80 of $100.00 used",
        ] {
            assert!(output.contains(expected), "{expected}\n{output}");
        }
    }

    #[tokio::test]
    async fn a_typo_is_refused_before_anything_is_sent() {
        let mut setup = Setup::new("app-typo");
        let text = toml_of(&ai_vs_ai()).replace("rounds = 20", "round = 3");
        let options = setup.options(vec![setup.write("1-ai.toml", &text)]);

        let message = refused(setup.prepare_with(&options, Some(true)).await);

        assert!(
            message.contains("unknown field `round` (did you mean `rounds`?)"),
            "{message}"
        );
        assert!(setup.fake.calls().is_empty());
    }

    #[tokio::test]
    async fn a_short_run_must_name_its_own_series() {
        let mut setup = Setup::new("app-short-series");
        let options = Options {
            overrides: Overrides {
                rounds: Some(3),
                series: None,
            },
            ..setup.options(setup.two_matchups())
        };

        let message = refused(setup.prepare_with(&options, Some(true)).await);

        assert!(
            message.contains("--series december-eval-dry-run"),
            "{message}"
        );
        assert!(setup.fake.calls().is_empty());
    }

    #[tokio::test]
    async fn a_model_the_referee_does_not_offer_is_refused() {
        let mut setup = Setup::new("app-catalogue");
        let unknown = TournamentConfig {
            blue: BluePlayer::Ai(AiPlayer::new("claude-unknown")),
            ..ai_vs_ai()
        };
        let options = setup.options(vec![setup.write("1-ai.toml", &toml_of(&unknown))]);

        let message = refused(setup.prepare_with(&options, Some(true)).await);

        assert!(
            message.contains("1-ai: blue.model `claude-unknown` is not a model of the catalogue"),
            "{message}"
        );
        assert_eq!(setup.fake.calls(), [Call::Models]);
    }

    #[tokio::test]
    async fn nothing_is_created_without_a_yes() {
        let mut setup = Setup::new("app-confirm");
        let options = Options {
            yes: false,
            ..setup.options(setup.two_matchups())
        };

        assert_eq!(
            refused(setup.prepare_with(&options, Some(false)).await),
            "Not started."
        );
        assert!(refused(setup.prepare_with(&options, None).await).contains("pass --yes"));
        assert!(!setup.out_dir().join(STATE_FILE).exists());

        let Prepared::Ready(_) = setup.prepare_with(&options, Some(true)).await else {
            panic!("not ready");
        };
        assert!(setup.out_dir().join(STATE_FILE).exists());
    }

    #[tokio::test]
    async fn a_directory_in_use_is_left_alone() {
        let mut setup = Setup::new("app-locked");
        let options = setup.options(setup.two_matchups());
        let _held = OutputDir::open(&setup.out_dir()).unwrap();

        let outcome = done(setup.prepare_with(&options, Some(true)).await);

        assert!(
            matches!(outcome, Outcome::Blocked(Blocked::Locked { .. })),
            "{outcome:?}"
        );
        assert!(setup.fake.calls().is_empty());
    }

    #[tokio::test]
    async fn a_run_is_resumed_with_the_files_it_was_started_with() {
        let mut setup = Setup::new("app-resume-mismatch");
        let configs = setup.two_matchups();
        let options = setup.options(configs.clone());
        let Prepared::Ready(_) = setup.prepare_with(&options, Some(true)).await else {
            panic!("not ready");
        };

        let changed = TournamentConfig {
            rounds: 10,
            ..ai_vs_runbook()
        };
        setup.write("2-runbook.toml", &toml_of(&changed));
        let message = refused(setup.prepare_with(&options, Some(true)).await);

        assert!(
            message.contains("`2-runbook` was started with another configuration"),
            "{message}"
        );
        assert!(message.contains("rounds: 20, not 10"), "{message}");
    }

    fn with_step(setup: &Setup, configs: &[PathBuf], index: usize, step: Step) {
        let plan: Vec<_> = configs
            .iter()
            .map(|path| crate::config::load(path).unwrap())
            .collect();
        let mut state = RunState::new(&plan, "http://referee/", at("21:00:00"));
        state.set(index, step);
        fs::create_dir_all(setup.out_dir()).unwrap();
        state.save(&setup.out_dir(), at("21:00:00")).unwrap();
    }

    fn saved_step(dir: &Path, index: usize) -> Step {
        RunState::load(dir)
            .unwrap()
            .unwrap()
            .step(index)
            .unwrap()
            .clone()
    }

    #[tokio::test]
    async fn forget_discards_a_doubt_but_never_a_finished_matchup() {
        let mut setup = Setup::new("app-forget");
        let configs = setup.two_matchups();
        let creating = Step::Creating {
            requested_at: at("21:00:00"),
            latest_before: None,
        };
        with_step(&setup, &configs, 0, creating);
        let options = Options {
            forget: vec!["1-ai".to_owned()],
            ..setup.options(configs.clone())
        };

        let Prepared::Ready(_) = setup.prepare_with(&options, Some(true)).await else {
            panic!("not ready");
        };
        assert_eq!(saved_step(&setup.out_dir(), 0), Step::Pending);
        assert!(setup.output().contains("1-ai: forgotten (creation sent at"));

        let id = setup.fake.insert(ai_vs_ai(), 20);
        let over = setup.fake.tournament(id);
        with_step(&setup, &configs, 0, Step::Ended { tournament: over });
        let message = refused(setup.prepare_with(&options, Some(true)).await);
        assert!(
            message.contains("1-ai cannot be forgotten: its tournament is over"),
            "{message}"
        );

        let unknown = Options {
            forget: vec!["9-other".to_owned()],
            ..setup.options(configs)
        };
        assert!(refused(setup.prepare_with(&unknown, Some(true)).await)
            .contains("`9-other` is not a matchup of this run"));
    }

    #[tokio::test]
    async fn a_creation_in_doubt_is_shown_in_the_plan() {
        let mut setup = Setup::new("app-plan-doubt");
        let configs = setup.two_matchups();
        let creating = Step::Creating {
            requested_at: at("21:00:00"),
            latest_before: None,
        };
        with_step(&setup, &configs, 1, creating.clone());
        let options = Options {
            dry_run: true,
            ..setup.options(configs)
        };

        assert_eq!(
            done(setup.prepare_with(&options, None).await),
            Outcome::Checked
        );

        let output = setup.output();
        assert!(
            output.contains("(resuming the run started 2026-12-07 21:00Z)"),
            "{output}"
        );
        assert!(
            output.contains(
                "  2-runbook: Red claude-sonnet-5-5 (API credits) vs Blue runbook, 20 rounds\n    \
                 creation sent at 2026-12-07 21:00Z without an answer: to be checked before \
                 anything else\n    to create; estimate of the referee:"
            ),
            "{output}"
        );
        assert_eq!(saved_step(&setup.out_dir(), 1), creating);
    }

    #[tokio::test]
    async fn adopt_takes_a_tournament_of_the_same_matchup_only() {
        let mut setup = Setup::new("app-adopt");
        let configs = setup.two_matchups();
        let ours = setup.fake.insert(ai_vs_ai(), 3);
        let other = setup.fake.insert(ai_vs_runbook(), 20);

        let wrong = Options {
            adopt: vec![AdoptArg {
                label: "1-ai".to_owned(),
                id: other,
            }],
            ..setup.options(configs.clone())
        };
        let message = refused(setup.prepare_with(&wrong, Some(true)).await);
        assert!(
            message.contains(&format!("tournament {other} is not 1-ai")),
            "{message}"
        );

        let right = Options {
            adopt: vec![format!("1-ai={ours}").parse().unwrap()],
            ..setup.options(configs)
        };
        let Prepared::Ready(_) = setup.prepare_with(&right, Some(true)).await else {
            panic!("not ready");
        };
        assert!(matches!(
            saved_step(&setup.out_dir(), 0),
            Step::Running {
                tournament_id,
                origin: Origin::Adopted,
                ..
            } if tournament_id == ours
        ));
    }

    #[test]
    fn an_adopt_argument_is_a_label_and_an_id() {
        let id = crate::testing::tournament_id(1);

        assert_eq!(
            format!("1-ai={id}").parse::<AdoptArg>(),
            Ok(AdoptArg {
                label: "1-ai".to_owned(),
                id,
            })
        );
        assert!("1-ai".parse::<AdoptArg>().is_err());
        assert!("1-ai=42".parse::<AdoptArg>().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_ends_with_its_credits_and_the_extrapolation_to_the_files() {
        let mut setup = Setup::new("app-run");
        let options = Options {
            overrides: Overrides {
                rounds: Some(3),
                series: Some("dry".to_owned()),
            },
            ..setup.options(setup.two_matchups())
        };
        let Prepared::Ready(ready) = setup.prepare_with(&options, Some(true)).await else {
            panic!("not ready");
        };

        let outcome = ready
            .run(&setup.fake, &setup.clock, &mut setup.out, Cancel::never())
            .await
            .unwrap();

        assert_eq!(outcome, Outcome::Finished);
        let output = setup.output();
        for expected in [
            "  1-ai: finished, 3 rounds measured:",
            "a full tournament of 20 rounds at this pace:",
            "  Credits used by this run: ",
            "  Full tournaments of the files at the measured pace: ",
            "  Full run (extrapolated from the rounds played): ",
        ] {
            assert!(output.contains(expected), "{expected}\n{output}");
        }

        let mut shown = Vec::new();
        assert!(status(&setup.out_dir(), &mut shown).unwrap());
        let shown = String::from_utf8(shown).unwrap();
        assert!(
            shown.contains(
                "  2-runbook: Red claude-sonnet-5-5 (API credits) vs Blue runbook, 3 rounds"
            ),
            "{shown}"
        );
        assert!(shown.contains("finished, exported to"), "{shown}");
    }

    #[test]
    fn status_says_when_there_is_no_run() {
        let temp = TempDir::new("app-status-none");
        let mut shown = Vec::new();

        assert!(!status(temp.path(), &mut shown).unwrap());
        assert!(String::from_utf8(shown).unwrap().starts_with("No run in"));
    }
}
