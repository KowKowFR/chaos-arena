//! The agent API over HTTP, on an engine on fakes and Tokio's paused clock:
//! the keys, the order of the checks, and each endpoint with its errors.

use std::time::Duration;

use axum::http::{Method, StatusCode};
use axum::Router;
use common::agent_api::{paths, ErrorCode};
use common::{Phase, Round, RoundId};
use serde_json::{json, Value};

use crate::bus::EventBus;
use crate::engine::Engine;
use crate::state::AppState;
use crate::test_support::{config, idle_engine, send, state_with_engine, BLUE_KEY, RED_KEY};

const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
const KEY: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d03";

fn bearer(key: &str) -> String {
    format!("Bearer {key}")
}

struct Api {
    state: AppState,
}

impl Api {
    fn new() -> Self {
        let events = EventBus::in_memory().0;
        Self {
            state: state_with_engine(events.clone(), idle_engine(events)),
        }
    }

    fn app(&self) -> Router {
        crate::agents_app(self.state.clone())
    }

    fn engine(&self) -> &Engine {
        &self.state.engine
    }

    async fn get(&self, path: &str, key: Option<&str>) -> (StatusCode, Value) {
        let authorization = key.map(bearer);
        let headers: Vec<(&str, &str)> = authorization
            .as_deref()
            .map(|value| vec![("authorization", value)])
            .unwrap_or_default();
        send(self.app(), Method::GET, path, &headers, "").await
    }

    async fn post(
        &self,
        path: &str,
        key: &str,
        idempotency: Option<&str>,
        body: &str,
    ) -> (StatusCode, Value) {
        let authorization = bearer(key);
        let mut headers = vec![
            ("authorization", authorization.as_str()),
            ("content-type", "application/json"),
        ];
        if let Some(idempotency) = idempotency {
            headers.push(("idempotency-key", idempotency));
        }
        send(self.app(), Method::POST, path, &headers, body).await
    }

    /// Starts a tournament and waits for a round in `phase`.
    async fn round_in(&self, phase: Phase) -> Round {
        let config = common::read_api::TournamentConfig::new(
            common::read_api::RedPlayer::Random { seed: Some(1) },
            common::read_api::BluePlayer::Runbook,
        );
        self.engine().create_tournament(config).await.unwrap();
        self.wait_for(phase).await
    }

    async fn wait_for(&self, phase: Phase) -> Round {
        let mut changes = self.engine().subscribe();
        tokio::time::timeout(Duration::from_secs(3_600), async move {
            loop {
                if let Some(round) = &changes.borrow_and_update().round {
                    if round.phase == phase {
                        return round.clone();
                    }
                }
                changes.changed().await.unwrap();
            }
        })
        .await
        .unwrap()
    }
}

fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or_default()
}

const ATTACK: &str = r#"{ "kind": "network_latency", "target": "notifier", "intensity": 600, "justification": "Blue missed two network faults out of six." }"#;
const CORRECT: &str = r#"{ "service": "notifier", "kind": "network_latency" }"#;

// --- Keys ------------------------------------------------------------------

#[tokio::test]
async fn every_request_needs_the_key_of_a_side() {
    let api = Api::new();
    let current = paths::CURRENT_ROUND;

    for (headers, case) in [
        (vec![], "no header"),
        (vec![("authorization", "Bearer nope")], "unknown key"),
        (vec![("authorization", RED_KEY)], "no scheme"),
        (
            vec![("authorization", "Basic cmVkOnJlZA==")],
            "another scheme",
        ),
    ] {
        let (status, body) = send(api.app(), Method::GET, current, &headers, "").await;

        assert_eq!(status, StatusCode::UNAUTHORIZED, "{case}");
        assert_eq!(code(&body), "unauthorized", "{case}");
        let text = body.to_string();
        assert!(
            !text.contains(RED_KEY) && !text.contains(BLUE_KEY),
            "{text}"
        );
    }
}

#[tokio::test]
async fn the_side_comes_from_the_key_and_the_scheme_is_case_insensitive() {
    let api = Api::new();

    let (red, red_body) = api.get(paths::CURRENT_ROUND, Some(RED_KEY)).await;
    let lower = format!("bearer {BLUE_KEY}");
    let (blue, blue_body) = send(
        api.app(),
        Method::GET,
        paths::CURRENT_ROUND,
        &[("authorization", lower.as_str())],
        "",
    )
    .await;

    assert_eq!((red, blue), (StatusCode::OK, StatusCode::OK));
    assert_eq!(red_body["side"], "red");
    assert_eq!(red_body["cursor"], "idle");
    assert_eq!(red_body["status"], json!(null));
    assert_eq!(blue_body["side"], "blue");
}

#[tokio::test]
async fn without_keys_the_agent_api_refuses_everybody() {
    let events = EventBus::in_memory().0;
    let mut state = state_with_engine(events.clone(), idle_engine(events));
    let mut keyless = config();
    keyless.agent_keys = None;
    state.config = std::sync::Arc::new(keyless);

    let (status, body) = send(
        crate::agents_app(state),
        Method::GET,
        paths::CURRENT_ROUND,
        &[("authorization", &bearer(RED_KEY))],
        "",
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body), "unauthorized");
}

// --- The order of the checks ----------------------------------------------------

#[tokio::test]
async fn the_key_is_checked_before_the_request_is_read() {
    let api = Api::new();

    let (status, body) = send(
        api.app(),
        Method::POST,
        &format!("/agents/rounds/{ROUND}/attack"),
        &[],
        "not json",
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body), "unauthorized");
}

#[tokio::test]
async fn a_request_that_cannot_be_read_is_refused_before_its_side() {
    let api = Api::new();
    let attack = format!("/agents/rounds/{ROUND}/attack");

    let cases = [
        (
            "/agents/rounds/not-a-uuid/attack".to_owned(),
            Some(KEY),
            ATTACK,
        ),
        (attack.clone(), None, ATTACK),
        (attack.clone(), Some("tool-call-1"), ATTACK),
        (attack.clone(), Some(KEY), "{"),
        (
            attack.clone(),
            Some(KEY),
            r#"{ "kind": "earthquake", "target": "tasks" }"#,
        ),
    ];
    for (path, idempotency, body) in cases {
        // Blue's key on Red's endpoint: still `invalid_request` first.
        let (status, answer) = api.post(&path, BLUE_KEY, idempotency, body).await;

        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{path} {idempotency:?} {body}"
        );
        assert_eq!(code(&answer), "invalid_request");
    }
    let (status, body) = api
        .get(
            &format!("{}?wait_ms=soon", paths::CURRENT_ROUND),
            Some(RED_KEY),
        )
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::BAD_REQUEST, "invalid_request")
    );
}

#[tokio::test]
async fn each_endpoint_belongs_to_its_side() {
    let api = Api::new();

    let (briefing, briefing_body) = api
        .get(&format!("/agents/rounds/{ROUND}/briefing"), Some(BLUE_KEY))
        .await;
    let (attack, attack_body) = api
        .post(
            &format!("/agents/rounds/{ROUND}/attack"),
            BLUE_KEY,
            Some(KEY),
            ATTACK,
        )
        .await;
    let (diagnosis, diagnosis_body) = api
        .post(
            &format!("/agents/rounds/{ROUND}/diagnosis"),
            RED_KEY,
            Some(KEY),
            CORRECT,
        )
        .await;

    assert_eq!(
        (briefing, attack, diagnosis),
        (
            StatusCode::FORBIDDEN,
            StatusCode::FORBIDDEN,
            StatusCode::FORBIDDEN
        )
    );
    assert_eq!(
        briefing_body,
        json!({ "error": { "code": "wrong_side", "message": "the briefing belongs to red" } })
    );
    assert_eq!(attack_body["error"]["message"], "the attack belongs to red");
    assert_eq!(
        diagnosis_body["error"]["message"],
        "the diagnosis belongs to blue"
    );
}

#[tokio::test]
async fn an_unknown_round_is_not_found() {
    let api = Api::new();

    let (status, body) = api
        .post(
            &format!("/agents/rounds/{ROUND}/attack"),
            RED_KEY,
            Some(KEY),
            ATTACK,
        )
        .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body,
        json!({ "error": { "code": "round_not_found", "message": format!("round {ROUND} does not exist") } })
    );
}

// --- A round over HTTP ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn red_reads_its_briefing_and_attacks_then_blue_diagnoses() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;

    let (status, briefing) = api.get(&paths::briefing(round.id), Some(RED_KEY)).await;
    assert_eq!(status, StatusCode::OK, "{briefing}");
    assert_eq!(briefing["catalogue"].as_array().unwrap().len(), 8);
    assert_eq!(
        briefing["catalogue"][1],
        json!({
            "kind": "network_latency",
            "targets": ["gateway", "tasks", "notifier"],
            "intensity": { "unit": "ms", "min": 200, "max": 1000 },
            "available": true,
            "combinable": true
        })
    );
    assert_eq!(briefing["history"], json!([]));
    assert!(!briefing["pair_rules"].as_array().unwrap().is_empty());

    let (status, accepted) = api
        .post(&paths::attack(round.id), RED_KEY, Some(KEY), ATTACK)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(accepted, json!({ "verdict": { "status": "accepted" } }));

    // Blue learns it is its turn, and nothing of the attack.
    let (_, current) = api.get(paths::CURRENT_ROUND, Some(BLUE_KEY)).await;
    assert_eq!(current["status"]["round"]["phase"], "in_progress");
    assert_eq!(
        current["status"]["budget"],
        json!({
            "calls": { "used": 0, "limit": 30 },
            "actions": { "used": 0, "limit": 4 },
            "diagnoses": { "used": 0, "limit": 3 }
        })
    );
    assert!(!current.to_string().contains("network_latency"));

    let diagnosis_key = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d04";
    let (status, graded) = api
        .post(
            &paths::diagnosis(round.id),
            BLUE_KEY,
            Some(diagnosis_key),
            CORRECT,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{graded}");
    assert_eq!(graded["call"]["tool"], "declare");
    assert_eq!(graded["call"]["side"], "blue");
    assert_eq!(
        graded["call"]["args"],
        json!({ "service": "notifier", "kind": "network_latency" })
    );
    assert_eq!(graded["call"]["verdict"], json!({ "status": "allowed" }));
    assert_eq!(graded["call"]["id"], graded["result"]["call_id"]);
    assert_eq!(graded["result"]["output"], "correct: 2 attempt(s) left");
    assert_eq!(graded["result"]["is_error"], false);
    assert_eq!(
        graded["result"]["diagnosis"],
        json!({
            "diagnosis": { "service": "notifier", "kind": "network_latency" },
            "outcome": "correct",
            "attempt": 1,
            "attempts_left": 2
        })
    );
    assert_eq!(graded["budget"]["calls"], json!({ "used": 1, "limit": 30 }));
    assert_eq!(
        graded["budget"]["diagnoses"],
        json!({ "used": 1, "limit": 3 })
    );

    // Blue's turn is over.
    let (status, body) = api
        .post(&paths::diagnosis(round.id), BLUE_KEY, Some(KEY), CORRECT)
        .await;
    assert_eq!((status, code(&body)), (StatusCode::CONFLICT, "wrong_phase"));
}

#[tokio::test(start_paused = true)]
async fn a_refused_attack_is_an_answer_and_a_reused_key_is_not() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;
    let too_hard = r#"{ "kind": "network_latency", "target": "tasks", "intensity": 5000, "justification": "" }"#;

    let (status, refused) = api
        .post(&paths::attack(round.id), RED_KEY, Some(KEY), too_hard)
        .await;
    let (again, replayed) = api
        .post(&paths::attack(round.id), RED_KEY, Some(KEY), too_hard)
        .await;
    let (reused, body) = api
        .post(&paths::attack(round.id), RED_KEY, Some(KEY), ATTACK)
        .await;

    assert_eq!((status, again), (StatusCode::OK, StatusCode::OK));
    assert_eq!(refused["verdict"]["status"], "refused");
    assert_eq!(refused["verdict"]["reason"], "out_of_bounds");
    assert_eq!(replayed, refused);
    assert_eq!(reused, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(code(&body), "idempotency_key_reused");
}

#[tokio::test(start_paused = true)]
async fn out_of_turn_requests_get_a_conflict_with_the_reason() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;

    let (early, early_body) = api
        .post(&paths::attack(round.id), RED_KEY, Some(KEY), ATTACK)
        .await;
    let (briefing, briefing_body) = api.get(&paths::briefing(round.id), Some(RED_KEY)).await;
    assert_eq!(
        (early, code(&early_body)),
        (StatusCode::CONFLICT, "wrong_phase")
    );
    assert_eq!(
        (briefing, code(&briefing_body)),
        (StatusCode::CONFLICT, "wrong_phase")
    );

    // The round times out in `attack`: Red was not there.
    api.wait_for(Phase::Attack).await;
    api.wait_for(Phase::Finished).await;
    let (late, late_body) = api
        .post(&paths::attack(round.id), RED_KEY, Some(KEY), ATTACK)
        .await;
    assert_eq!(
        (late, code(&late_body)),
        (StatusCode::CONFLICT, "round_finished")
    );
    let (_, current) = api.get(paths::CURRENT_ROUND, Some(RED_KEY)).await;
    assert_eq!(current["status"]["round"]["winner"], "blue");
    assert_eq!(current["status"]["phase_deadline"], json!(null));
}

#[tokio::test(start_paused = true)]
async fn a_held_status_is_answered_when_the_phase_changes() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    let (_, open) = api.get(paths::CURRENT_ROUND, Some(BLUE_KEY)).await;
    let cursor = open["cursor"].as_str().unwrap().to_owned();
    assert_eq!(cursor, format!("{}:open", round.id));

    let path = format!(
        "{}?after={}&wait_ms=20000",
        paths::CURRENT_ROUND,
        url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>()
    );
    let (status, moved) = api.get(&path, Some(BLUE_KEY)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(moved["cursor"], format!("{}:attack", round.id));
    assert_eq!(moved["status"]["round"]["phase"], "attack");
}

#[tokio::test(start_paused = true)]
async fn each_side_is_told_its_own_player_and_nothing_of_the_other() {
    use common::read_api::{AiPlayer, BluePlayer, Connection, RedPlayer, TournamentConfig};

    let api = Api::new();
    let (_, idle) = api.get(paths::CURRENT_ROUND, Some(RED_KEY)).await;
    assert_eq!(idle["status"], json!(null));

    let config = TournamentConfig::new(
        RedPlayer::Ai(AiPlayer::new("claude-haiku-5-5")),
        BluePlayer::Ai(AiPlayer {
            model: "qwen3:8b".to_owned(),
            connection: Connection::LocalOllama,
        }),
    );
    api.engine().create_tournament(config).await.unwrap();
    api.wait_for(Phase::Attack).await;

    let (_, red) = api.get(paths::CURRENT_ROUND, Some(RED_KEY)).await;
    let (_, blue) = api.get(paths::CURRENT_ROUND, Some(BLUE_KEY)).await;

    assert_eq!(
        red["status"]["player"],
        json!({ "kind": "ai", "model": "claude-haiku-5-5", "connection": "api_credits" })
    );
    assert_eq!(
        blue["status"]["player"],
        json!({ "kind": "ai", "model": "qwen3:8b", "connection": "local_ollama" })
    );
    assert!(!red.to_string().contains("qwen3"), "{red}");
    assert!(!red.to_string().contains("local_ollama"), "{red}");
    assert!(!blue.to_string().contains("claude-haiku-5-5"), "{blue}");
}

#[tokio::test]
async fn errors_of_the_engine_keep_their_code() {
    use crate::engine::RequestError;

    for (error, expected) in [
        (
            RequestError::RoundNotFound(RoundId(Default::default())),
            ErrorCode::RoundNotFound,
        ),
        (
            RequestError::WrongPhase("x".to_owned()),
            ErrorCode::WrongPhase,
        ),
        (
            RequestError::RoundFinished("x".to_owned()),
            ErrorCode::RoundFinished,
        ),
        (
            RequestError::KeyReused(KEY.parse().unwrap()),
            ErrorCode::IdempotencyKeyReused,
        ),
        (
            RequestError::Internal("disk full".into()),
            ErrorCode::Internal,
        ),
    ] {
        let error = super::AgentError::from(error);
        assert_eq!(error.code(), &expected);
    }
}

// --- The tools ------------------------------------------------------------------------

mod tools;
