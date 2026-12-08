//! The committed configuration files (M6-02): each one valid for the runner,
//! and together the three matchups of the evaluation in one series. A file
//! that breaks any of this cannot be merged.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::read_api::{BluePlayer, Connection, RedPlayer, TournamentConfig};
use eval::config::{check_series, load, MatchupFile};

/// The models of the roadmap (M4-06).
const MODELS: [&str; 4] = [
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
    "claude-fable-5-2",
];

fn configs_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("configs")
}

/// Every file of the folder, in the order a shell glob gives them.
fn committed() -> Vec<MatchupFile> {
    let mut paths: Vec<PathBuf> = fs::read_dir(configs_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|path| {
            assert_eq!(
                path.extension().and_then(|extension| extension.to_str()),
                Some("toml"),
                "{}: only configuration files belong in this folder",
                path.display()
            );
            load(path).unwrap_or_else(|error| panic!("{error}"))
        })
        .collect()
}

fn rules(config: &TournamentConfig) -> impl PartialEq + std::fmt::Debug {
    (
        config.rounds,
        config.max_round_duration_ms,
        config.blue_budget,
        config.faults.clone(),
    )
}

#[test]
fn every_committed_file_is_read_strictly_and_follows_the_rules() {
    for file in committed() {
        assert_eq!(file.config.problems(), [], "{}", file.path.display());
        assert!(
            file.config
                .name
                .as_deref()
                .is_some_and(|name| !name.is_empty()),
            "{} has no name",
            file.path.display()
        );
        for player in [file.config.red.ai(), file.config.blue.ai()]
            .into_iter()
            .flatten()
        {
            assert!(
                MODELS.contains(&player.model.as_str()),
                "{}: `{}` is not a model of the roadmap",
                file.path.display(),
                player.model
            );
            assert_eq!(
                player.connection,
                Connection::ApiCredits,
                "{}: the evaluation is paid with the API credits",
                file.path.display()
            );
        }
    }
}

#[test]
fn the_files_are_the_three_matchups_of_one_series() {
    let files = committed();
    assert_eq!(files.len(), 3, "M6-02 has three matchups");
    let series = check_series(&files).unwrap();
    assert!(!series.is_empty());

    let [ai_vs_ai, ai_vs_runbook, random_vs_ai] = &files[..] else {
        unreachable!();
    };
    let (RedPlayer::Ai(red_1), BluePlayer::Ai(blue_1)) =
        (&ai_vs_ai.config.red, &ai_vs_ai.config.blue)
    else {
        panic!("{}: Red AI against Blue AI", ai_vs_ai.path.display());
    };
    let (RedPlayer::Ai(red_2), BluePlayer::Runbook) =
        (&ai_vs_runbook.config.red, &ai_vs_runbook.config.blue)
    else {
        panic!(
            "{}: Red AI against the runbook",
            ai_vs_runbook.path.display()
        );
    };
    let (RedPlayer::Random { seed }, BluePlayer::Ai(blue_3)) =
        (&random_vs_ai.config.red, &random_vs_ai.config.blue)
    else {
        panic!(
            "{}: random Red against Blue AI",
            random_vs_ai.path.display()
        );
    };

    // Comparable matchups: the same attacker against Blue AI and the
    // runbook, the same defender against Red AI and the random baseline.
    assert_eq!(red_1, red_2);
    assert_eq!(blue_1, blue_3);
    assert!(
        seed.is_some(),
        "the random Red needs a fixed seed to be reproducible"
    );

    // The same rules everywhere, for the full run.
    for file in &files {
        assert_eq!(
            rules(&file.config),
            rules(&ai_vs_ai.config),
            "{}",
            file.path.display()
        );
        assert_eq!(
            file.config.rounds,
            TournamentConfig::MAX_ROUNDS,
            "{}: the full run plays 20 rounds; the cost dry run passes --rounds 3 instead",
            file.path.display()
        );
    }

    let names: BTreeSet<_> = files.iter().map(|file| file.config.name.clone()).collect();
    assert_eq!(names.len(), 3, "each matchup has a name of its own");
}
