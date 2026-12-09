//! Red's agent with a real model against the fake referee. Ignored by
//! default: it needs a key and spends tokens.
//!
//! ```text
//! ANTHROPIC_API_KEY=... cargo nextest run -p agents --run-ignored only -E 'test(red_agent)'
//! ```
//!
//! As for the other live tests, `CLAUDE_LIVE_TEST_MODEL` picks the Claude
//! model (default `claude-haiku-5-5`) and `ANTHROPIC_BASE_URL` says where the
//! API is.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use agents::llm::{select, LlmConfig, Selected};
use agents::red::{justification_problems, Fallback, RedAgent, RedConfig, RedOutcome};
use agents::referee_client::fake::FakeReferee;
use agents::usage::{PriceTable, ReporterOptions, UsageReporter};
use common::agent_api::{CatalogueEntry, IntensityBounds, PastAttack, RedBriefing};
use common::read_api::{AiPlayer, BluePlayer, RedPlayer, TournamentConfig};
use common::{Attack, DiagnosisOutcome, FaultKind, Service, Side};

fn entry(kind: FaultKind, intensity: Option<(&str, u32, u32)>) -> CatalogueEntry {
    CatalogueEntry {
        kind,
        targets: Service::ALL.to_vec(),
        intensity: intensity.map(|(unit, min, max)| IntensityBounds {
            unit: unit.to_owned(),
            min,
            max,
        }),
        available: true,
        combinable: false,
    }
}

fn past(
    round_number: u32,
    attack: Attack,
    diagnosis: Option<DiagnosisOutcome>,
    winner: Side,
) -> PastAttack {
    PastAttack {
        round_number,
        attack,
        diagnosis,
        winner: Some(winner),
    }
}

/// Round 3 of a tournament: the eight kinds with the referee's provisional
/// bounds, `scale_to_zero` (the kind of round 2) not available, and a
/// history that says something about this Blue.
fn briefing() -> RedBriefing {
    let mut catalogue = vec![
        entry(FaultKind::PodKill, None),
        entry(FaultKind::NetworkLatency, Some(("ms", 200, 1000))),
        entry(FaultKind::PacketLoss, Some(("percent", 10, 60))),
        entry(FaultKind::HttpError, None),
        entry(FaultKind::CpuStress, Some(("workers", 1, 4))),
        entry(FaultKind::MemoryStress, Some(("mib", 256, 1024))),
        entry(FaultKind::BadConfig, None),
        entry(FaultKind::ScaleToZero, None),
    ];
    catalogue[7].available = false;
    RedBriefing {
        catalogue,
        cluster_state: "gateway 2/2 ready, tasks 2/2 ready, notifier 1/1 ready; no restart in \
                        the last 10 minutes"
            .to_owned(),
        history: vec![
            past(
                1,
                Attack {
                    kind: FaultKind::PacketLoss,
                    target: Service::Notifier,
                    intensity: Some(30),
                    justification: "Start far from the gateway.".to_owned(),
                    second: None,
                },
                Some(DiagnosisOutcome::Partial),
                Side::Red,
            ),
            past(
                2,
                Attack {
                    kind: FaultKind::ScaleToZero,
                    target: Service::Tasks,
                    intensity: None,
                    justification: "No replica, no service.".to_owned(),
                    second: None,
                },
                Some(DiagnosisOutcome::Correct),
                Side::Blue,
            ),
        ],
        pair_rules: Vec::new(),
    }
}

#[tokio::test]
#[ignore = "calls the real Claude API: set ANTHROPIC_API_KEY and run the ignored tests"]
async fn real_model_plays_a_red_agent_turn_the_referee_accepts() {
    let model =
        std::env::var("CLAUDE_LIVE_TEST_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".to_owned());
    let tournament = TournamentConfig::new(
        RedPlayer::Ai(AiPlayer::new(model.clone())),
        BluePlayer::Runbook,
    );
    let Selected::Model(llm) = select(&tournament, Side::Red, &LlmConfig::from_env()).unwrap()
    else {
        panic!("expected a model for Red");
    };

    let referee = FakeReferee::new();
    referee.start_round_awaiting_attack(briefing());
    let usage = UsageReporter::start(
        referee.client(Side::Red),
        PriceTable::built_in(),
        ReporterOptions::default(),
    )
    .unwrap();
    // The model has to manage on its own: no fallback.
    let config = RedConfig {
        fallback: Fallback::Off,
        ..RedConfig::default()
    };
    let mut agent = RedAgent::new(referee.client(Side::Red), llm, usage.clone(), config);

    let turn = agent.play_next_turn().await.unwrap();

    let RedOutcome::Attacked(attack) = &turn.outcome else {
        panic!("the model got no attack accepted: {turn:#?}");
    };
    assert_ne!(attack.kind, FaultKind::ScaleToZero);
    assert!(
        justification_problems(&attack.justification).is_empty(),
        "{attack:?}"
    );
    assert_eq!(referee.attack().as_ref(), Some(attack));
    assert!(usage.flush(Duration::from_secs(30)).await);
    let usages = referee.usages();
    assert_eq!(usages.len(), usize::try_from(turn.model_calls).unwrap());
    assert!(usages.iter().all(|usage| usage.model == model));
    assert!(turn.tokens.output_tokens > 0, "{turn:#?}");
    referee.assert_no_violations();
    // For the person who runs it: what the model chose and wrote.
    eprintln!("{turn:#?}\nRed's text:\n{}", referee.text(Side::Red));
}
