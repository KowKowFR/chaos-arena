//! Tournament runner: plays tournaments on the referee from configuration
//! files, waits for them and exports their results. See `eval --help`.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use eval::app::{self, AdoptArg, Options, Prepared};
use eval::config::Overrides;
use eval::format::parse_duration;
use eval::http::HttpReferee;
use eval::run::{Cancel, Settings, SystemClock};

const AFTER_HELP: &str = "\
Resuming: run the same command again, with the same --out. The state file in that directory says
what was started; nothing is created twice. Ctrl-c stops the runner, never the tournament.

Exit codes: 0 finished (or dry run passed), 1 error, 2 bad command line, 3 refused (nothing
started), 4 a tournament was stopped by the referee, 5 a person has to look (the message says
what), 6 gave up on the referee, 130 interrupted.";

/// Plays Chaos Arena tournaments on the referee from configuration files,
/// waits for them and exports their results as JSON and CSV.
#[derive(Debug, Parser)]
#[command(name = "eval", version, after_help = AFTER_HELP)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Plays one matchup: creates its tournament, waits for its end, exports its results.
    Run(RunArgs),
    /// Plays the matchups of a series one after the other, then exports the whole series.
    Series(SeriesArgs),
    /// Shows what the state file of an output directory says, without calling the referee.
    Status(StatusArgs),
}

#[derive(Debug, Args)]
struct RunArgs {
    /// Configuration file of the matchup (TOML).
    config: PathBuf,
    #[command(flatten)]
    common: CommonArgs,
}

#[derive(Debug, Args)]
struct SeriesArgs {
    /// Configuration files of the matchups (TOML), in the order to play them.
    #[arg(required = true)]
    configs: Vec<PathBuf>,
    /// After a matchup stopped by the referee, play the next ones anyway (by default the series
    /// halts, so that a broken cluster does not add failed tournaments to the series).
    #[arg(long)]
    keep_going: bool,
    #[command(flatten)]
    common: CommonArgs,
}

#[derive(Debug, Args)]
struct StatusArgs {
    /// Output directory of the run.
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
}

#[derive(Debug, Args)]
struct CommonArgs {
    /// Directory of the state file and of the exports; created if needed. Rerun with the same
    /// directory to resume.
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// Address of the referee.
    #[arg(
        long,
        value_name = "URL",
        env = "ARENA_REFEREE_URL",
        default_value = "http://127.0.0.1:8080"
    )]
    referee: String,
    /// Plays N rounds instead of the number of the files (3 for the cost dry run). The end of
    /// the run extrapolates the credits to the number of the files.
    #[arg(long, value_name = "N")]
    rounds: Option<u32>,
    /// Files the tournaments under this series instead of the series of the files. Required with
    /// --rounds, so that a short run is not compared with the full ones.
    #[arg(long, value_name = "NAME")]
    series: Option<String>,
    /// Checks the files against the referee and prints its estimates; creates nothing.
    #[arg(long)]
    dry_run: bool,
    /// Starts without asking for a confirmation.
    #[arg(long, short = 'y')]
    yes: bool,
    /// Takes tournament ID as the tournament of the matchup LABEL, after checking its
    /// configuration. For a creation the runner could not settle, or a tournament started
    /// elsewhere.
    #[arg(long, value_name = "LABEL=ID")]
    adopt: Vec<AdoptArg>,
    /// Discards what the state file says about the matchup LABEL, which is then created again.
    /// Only for a creation in doubt or a tournament the referee no longer knows.
    #[arg(long, value_name = "LABEL")]
    forget: Vec<String>,
    /// Time between two polls of the results.
    #[arg(long, value_name = "DURATION", default_value = "15s", value_parser = parse_duration)]
    poll_interval: Duration,
    /// How long the referee may fail without a break before the runner gives up.
    #[arg(long, value_name = "DURATION", default_value = "6h", value_parser = parse_duration)]
    give_up_after: Duration,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match execute(cli).await {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn execute(cli: Cli) -> anyhow::Result<u8> {
    let (configs, series, keep_going, common) = match cli.command {
        Command::Status(args) => {
            let found = app::status(&args.out, &mut io::stdout())?;
            return Ok(if found { 0 } else { 1 });
        }
        Command::Run(args) => (vec![args.config], false, false, args.common),
        Command::Series(args) => (args.configs, true, args.keep_going, args.common),
    };

    let api = HttpReferee::new(&common.referee).context("invalid --referee")?;
    let options = Options {
        configs,
        series,
        out: common.out,
        referee: api.base_url().to_owned(),
        overrides: Overrides {
            rounds: common.rounds,
            series: common.series,
        },
        dry_run: common.dry_run,
        yes: common.yes,
        adopt: common.adopt,
        forget: common.forget,
        settings: Settings {
            poll_interval: common.poll_interval,
            give_up_after: common.give_up_after,
            keep_going,
            ..Settings::default()
        },
    };

    let clock = SystemClock;
    let mut stdout = io::stdout();
    let prepared = app::prepare(&options, &api, &clock, &mut stdout, &mut confirm).await?;
    let outcome = match prepared {
        Prepared::Done(outcome) => outcome,
        Prepared::Ready(ready) => {
            let cancel = stop_on_ctrl_c();
            ready.run(&api, &clock, &mut stdout, cancel).await?
        }
    };

    println!("\n{outcome}");
    Ok(outcome.exit_code())
}

/// A token that the first ctrl-c triggers. The second one quits at once:
/// the state file is always consistent on the disk.
fn stop_on_ctrl_c() -> Cancel {
    let (sender, cancel) = Cancel::pair();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!(
                "\nctrl-c: the runner stops after the current request. The tournament goes on \
                 on the referee. Press ctrl-c again to quit at once."
            );
            let _ = sender.send(true);
            if tokio::signal::ctrl_c().await.is_ok() {
                std::process::exit(130);
            }
        }
    });
    cancel
}

/// Asks on the terminal; `None` when there is none.
fn confirm(question: &str) -> Option<bool> {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        return None;
    }
    print!("{question} [y/N] ");
    io::stdout().flush().ok()?;
    let mut answer = String::new();
    stdin.lock().read_line(&mut answer).ok()?;
    Some(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}
