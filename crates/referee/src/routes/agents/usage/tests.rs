//! `POST /agents/usage` over HTTP, on an engine on fakes and Tokio's paused
//! clock: the order of the checks, one record per key, every phase, and what
//! is published.

use std::slice;
use std::sync::Arc;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use axum::Router;
use common::agent_api::paths;
use common::read_api::{BluePlayer, RedPlayer, TournamentConfig, UsageBySide};
use common::{EventPayload, LlmUsage, Phase, Round, RoundId, Side, Timestamp};
use serde_json::{json, Value};
use sqlx::types::Uuid;

use super::{unstorable, MAX_STORED};
use crate::bus::{EventBus, MemoryEventStore};
use crate::engine::{Engine, GameStore, MemoryGameStore};
use crate::state::AppState;
use crate::test_support::{deps, send, state_with_engine, BLUE_KEY, RED_KEY};

/// A round no tournament has.
const UNKNOWN_ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9dff";

const ATTACK: &str = r#"{ "kind": "network_latency", "target": "notifier", "intensity": 600, "justification": "Blue missed two network faults out of six." }"#;

/// The `n`th idempotency key of a test.
fn key(n: u128) -> String {
    Uuid::from_u128(0x0193_a0c2_7d1e_7b3a_9c4f_0000_0000_0000 + n).to_string()
}

/// A call of `side` in `round`; `n` makes its counts unique.
fn call(round: RoundId, side: Side, n: u64) -> LlmUsage {
    LlmUsage {
        round_id: round,
        side,
        model: match side {
            Side::Red => "claude-sonnet-5-5",
            Side::Blue => "claude-opus-5-5",
        }
        .to_owned(),
        input_tokens: 3_000 + n,
        output_tokens: 200 + n,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: 1_800,
        duration_ms: 2_000 + n,
        cost_micro_usd: 17_000 + n,
    }
}

/// A call that ended before the model said anything: the agents report it
/// with zero tokens and a zero cost (M4-05).
fn cancelled(round: RoundId, side: Side) -> LlmUsage {
    LlmUsage {
        input_tokens: 0,
        output_tokens: 0,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: 0,
        duration_ms: 30_000,
        cost_micro_usd: 0,
        ..call(round, side, 0)
    }
}

fn json_of(usage: &LlmUsage) -> String {
    serde_json::to_string(usage).unwrap()
}

fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or_default()
}

fn side_key(side: Side) -> &'static str {
    match side {
        Side::Red => RED_KEY,
        Side::Blue => BLUE_KEY,
    }
}

/// The agent API on an engine whose record and events the test can read.
struct Api {
    state: AppState,
    store: Arc<MemoryGameStore>,
    events: Arc<MemoryEventStore>,
}

impl Api {
    fn new() -> Self {
        let (bus, events) = EventBus::in_memory();
        let store = Arc::new(MemoryGameStore::with_events(Arc::clone(&events)));
        let mut deps = deps(bus.clone());
        deps.store = Arc::clone(&store) as Arc<dyn GameStore>;
        Self {
            state: state_with_engine(bus, Engine::idle(deps)),
            store,
            events,
        }
    }

    fn app(&self) -> Router {
        crate::agents_app(self.state.clone())
    }

    /// Sends a usage report with the key of `as_side`, the idempotency key
    /// `idempotency` and the raw `body`.
    async fn send(
        &self,
        as_side: Side,
        idempotency: Option<&str>,
        body: &str,
    ) -> (StatusCode, Value) {
        let authorization = format!("Bearer {}", side_key(as_side));
        let mut headers = vec![
            ("authorization", authorization.as_str()),
            ("content-type", "application/json"),
        ];
        if let Some(idempotency) = idempotency {
            headers.push(("idempotency-key", idempotency));
        }
        send(self.app(), Method::POST, paths::USAGE, &headers, body).await
    }

    /// Reports `usage` with the key of its side.
    async fn report(&self, idempotency: &str, usage: &LlmUsage) -> (StatusCode, Value) {
        self.send(usage.side, Some(idempotency), &json_of(usage))
            .await
    }

    /// Starts a tournament of one round and waits for it in `phase`.
    async fn round_in(&self, phase: Phase) -> Round {
        let config = TournamentConfig {
            rounds: 1,
            ..TournamentConfig::new(RedPlayer::Random { seed: Some(1) }, BluePlayer::Runbook)
        };
        self.state.engine.create_tournament(config).await.unwrap();
        self.wait_for(phase).await
    }

    async fn wait_for(&self, phase: Phase) -> Round {
        let mut changes = self.state.engine.subscribe();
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

    /// The calls recorded for `round`, in order.
    fn stored(&self, round: RoundId) -> Vec<LlmUsage> {
        self.store
            .usages_of(round)
            .into_iter()
            .map(|(usage, _)| usage)
            .collect()
    }

    /// The `llm.usage` events published, in stream order, with their `seq`
    /// and their instant.
    fn published(&self) -> Vec<(u64, Timestamp, LlmUsage)> {
        self.events
            .events()
            .into_iter()
            .filter_map(|event| match event.payload {
                EventPayload::LlmUsage(usage) => {
                    assert_eq!(event.round_id, usage.round_id, "the round of the event");
                    Some((event.seq, event.at, usage))
                }
                _ => None,
            })
            .collect()
    }

    fn published_calls(&self) -> Vec<LlmUsage> {
        self.published()
            .into_iter()
            .map(|(_, _, usage)| usage)
            .collect()
    }

    /// The `seq` of the first event named `name`.
    fn seq_of(&self, name: &str) -> u64 {
        self.events
            .events()
            .iter()
            .find(|event| event.payload.name() == name)
            .map(|event| event.seq)
            .unwrap_or_else(|| panic!("no `{name}` event"))
    }
}

// --- What is stored and published -------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_report_is_stored_then_published_as_llm_usage() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    let usage = call(round.id, Side::Blue, 1);

    let (status, body) = api.report(&key(1), &usage).await;

    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(body, Value::Null);
    let stored = api.store.usages_of(round.id);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].0, usage);
    // The event is the record as it came, at the instant the referee
    // received it, which is also the instant stored with it.
    let published = api.published();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].1, stored[0].1);
    assert_eq!(published[0].2, usage);
}

#[tokio::test(start_paused = true)]
async fn a_report_sent_again_with_its_key_is_answered_from_the_record() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    let usage = call(round.id, Side::Red, 1);
    let answers_before = api.store.answer_count();

    let first = api.report(&key(1), &usage).await;
    let again = api.report(&key(1), &usage).await;

    assert_eq!(first, (StatusCode::NO_CONTENT, Value::Null));
    assert_eq!(again, first);
    assert_eq!(api.stored(round.id), slice::from_ref(&usage));
    assert_eq!(api.published_calls(), [usage]);
    assert_eq!(api.store.answer_count(), answers_before + 1);
}

#[tokio::test(start_paused = true)]
async fn reports_sent_at_once_with_one_key_store_one_call() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    let usage = call(round.id, Side::Blue, 1);

    let one = key(1);
    let (first, second) = tokio::join!(api.report(&one, &usage), api.report(&one, &usage));

    assert_eq!(first.0, StatusCode::NO_CONTENT);
    assert_eq!(second.0, StatusCode::NO_CONTENT);
    assert_eq!(api.stored(round.id), slice::from_ref(&usage));
    assert_eq!(api.published_calls(), [usage]);
}

#[tokio::test(start_paused = true)]
async fn a_key_sent_again_with_another_record_is_refused_and_nothing_is_stored() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    let first = call(round.id, Side::Blue, 1);
    api.report(&key(1), &first).await;

    let other = call(round.id, Side::Blue, 2);
    let (status, body) = api.report(&key(1), &other).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        json!({ "error": {
            "code": "idempotency_key_reused",
            "message": format!("idempotency key {} was already used for a different request", key(1)),
        } })
    );
    assert_eq!(api.stored(round.id), slice::from_ref(&first));
    assert_eq!(api.published_calls(), [first]);
}

#[tokio::test(start_paused = true)]
async fn keys_are_scoped_by_side() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    let red = call(round.id, Side::Red, 1);
    let blue = call(round.id, Side::Blue, 1);

    let red_answer = api.report(&key(1), &red).await;
    let blue_answer = api.report(&key(1), &blue).await;

    assert_eq!(red_answer.0, StatusCode::NO_CONTENT);
    assert_eq!(blue_answer.0, StatusCode::NO_CONTENT);
    assert_eq!(api.stored(round.id), [red, blue]);
}

#[tokio::test(start_paused = true)]
async fn the_key_of_another_request_is_not_a_usage_key() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;
    let too_hard = r#"{ "kind": "network_latency", "target": "tasks", "intensity": 5000, "justification": "" }"#;
    let authorization = format!("Bearer {RED_KEY}");
    let attack_key = key(1);
    let headers = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
        ("idempotency-key", attack_key.as_str()),
    ];
    let (status, refused) = send(
        api.app(),
        Method::POST,
        &paths::attack(round.id),
        &headers,
        too_hard,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(refused["verdict"]["status"], "refused");

    let (status, body) = api.report(&key(1), &call(round.id, Side::Red, 1)).await;

    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNPROCESSABLE_ENTITY, "idempotency_key_reused")
    );
    assert!(api.stored(round.id).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_call_without_token_counts_is_stored_like_any_other() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    let usage = cancelled(round.id, Side::Blue);

    let (status, _) = api.report(&key(1), &usage).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(api.stored(round.id), slice::from_ref(&usage));
    assert_eq!(api.published_calls(), [usage]);
}

// --- Every phase, and after the round -------------------------------------------

#[tokio::test(start_paused = true)]
async fn reports_are_taken_in_every_phase_and_after_the_round_in_the_round_of_the_call() {
    let api = Api::new();
    let open = api.round_in(Phase::Open).await;
    let mut sent = vec![call(open.id, Side::Blue, 1)];
    api.report(&key(1), &sent[0]).await;

    api.wait_for(Phase::Attack).await;
    sent.push(call(open.id, Side::Red, 2));
    api.report(&key(2), &sent[1]).await;
    let authorization = format!("Bearer {RED_KEY}");
    let attack_key = key(100);
    let headers = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
        ("idempotency-key", attack_key.as_str()),
    ];
    let (status, _) = send(
        api.app(),
        Method::POST,
        &paths::attack(open.id),
        &headers,
        ATTACK,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    sent.push(call(open.id, Side::Blue, 3));
    api.report(&key(3), &sent[2]).await;

    // Blue never declares: the round times out and finishes, and a model
    // call that was still running when it did is reported after its end.
    let finished = api.wait_for(Phase::Finished).await;
    assert_eq!(finished.id, open.id);
    let late = cancelled(open.id, Side::Blue);
    let (status, body) = api.report(&key(4), &late).await;
    sent.push(late);

    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(api.stored(open.id), sent);
    assert_eq!(api.published_calls(), sent);
    // The late call is published after the end of its round, with the id
    // of its round.
    let (late_seq, _, _) = api.published()[3].clone();
    assert!(late_seq > api.seq_of("round.finished"));
    // Counting it changed nothing the agents see.
    let blue = format!("Bearer {BLUE_KEY}");
    let (_, current) = send(
        api.app(),
        Method::GET,
        paths::CURRENT_ROUND,
        &[("authorization", blue.as_str())],
        "",
    )
    .await;
    assert_eq!(current["status"]["round"]["phase"], "finished");
}

#[tokio::test(start_paused = true)]
async fn the_totals_of_a_round_are_the_sum_of_its_distinct_calls() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    let calls = [
        call(round.id, Side::Blue, 1),
        call(round.id, Side::Blue, 2),
        cancelled(round.id, Side::Blue),
        call(round.id, Side::Red, 1),
        call(round.id, Side::Red, 2),
    ];

    for (n, usage) in (1..).zip(&calls) {
        let (status, _) = api.report(&key(n), usage).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    // The second call's answer was lost: the agent sends it again, with its
    // key, and so does the cancelled call's.
    api.report(&key(2), &calls[1]).await;
    api.report(&key(3), &calls[2]).await;
    api.report(&key(2), &calls[1]).await;

    let totals = UsageBySide::from_calls(&api.stored(round.id));
    assert_eq!(totals, UsageBySide::from_calls(&calls));
    assert_eq!(totals.total.calls, 5);
    assert_eq!(totals.blue.calls, 3);
    assert_eq!(
        totals.total.cost_micro_usd,
        calls.iter().map(|call| call.cost_micro_usd).sum::<u64>()
    );
    assert_eq!(
        UsageBySide::from_calls(&api.published_calls()),
        UsageBySide::from_calls(&calls)
    );
}

#[tokio::test(start_paused = true)]
async fn a_referee_that_restarts_answers_the_keys_as_before() {
    let (bus, events) = EventBus::in_memory();
    let store = Arc::new(MemoryGameStore::with_events(Arc::clone(&events)));
    let first = Api::on(&bus, &events, &store).await;
    let round = first.round_in(Phase::Open).await;
    let usage = call(round.id, Side::Blue, 1);
    first.report(&key(1), &usage).await;
    first.state.engine.shutdown().await;

    let second = Api::on(&bus, &events, &store).await;
    let again = second.report(&key(1), &usage).await;
    let reused = second.report(&key(1), &call(round.id, Side::Blue, 2)).await;

    assert_eq!(again.0, StatusCode::NO_CONTENT);
    assert_eq!(
        (reused.0, code(&reused.1)),
        (StatusCode::UNPROCESSABLE_ENTITY, "idempotency_key_reused")
    );
    assert_eq!(second.stored(round.id), slice::from_ref(&usage));
    assert_eq!(second.published_calls(), [usage]);
}

impl Api {
    /// The agent API on an engine started on an existing record: a referee
    /// that restarts.
    async fn on(
        bus: &EventBus,
        events: &Arc<MemoryEventStore>,
        store: &Arc<MemoryGameStore>,
    ) -> Self {
        let mut deps = deps(bus.clone());
        deps.store = Arc::clone(store) as Arc<dyn GameStore>;
        Self {
            state: state_with_engine(bus.clone(), Engine::start(deps).await.unwrap()),
            store: Arc::clone(store),
            events: Arc::clone(events),
        }
    }
}

// --- The order of the checks -------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn the_key_of_a_side_is_checked_first() {
    let api = Api::new();

    for authorization in [None, Some("Bearer nope"), Some(RED_KEY)] {
        let mut headers = vec![("idempotency-key", "not a key")];
        if let Some(authorization) = authorization {
            headers.push(("authorization", authorization));
        }
        let (status, body) = send(api.app(), Method::POST, paths::USAGE, &headers, "{").await;

        assert_eq!(status, StatusCode::UNAUTHORIZED, "{authorization:?}");
        assert_eq!(code(&body), "unauthorized");
    }
}

#[tokio::test(start_paused = true)]
async fn a_report_that_cannot_be_read_is_refused_before_its_side() {
    let api = Api::new();
    let round: RoundId = UNKNOWN_ROUND.parse().unwrap();
    // A record of Red, sent with Blue's key: still `invalid_request` first.
    let red = call(round, Side::Red, 1);
    let mut huge = serde_json::to_value(&red).unwrap();
    huge["cost_micro_usd"] = json!(u64::MAX);
    let mut negative = serde_json::to_value(&red).unwrap();
    negative["input_tokens"] = json!(-1);
    let mut nameless = serde_json::to_value(&red).unwrap();
    nameless.as_object_mut().unwrap().remove("model");
    let with_nul = LlmUsage {
        model: "claude\u{0}".to_owned(),
        ..red.clone()
    };
    let one = key(1);
    let one = Some(one.as_str());

    let cases = [
        (
            None,
            json_of(&red),
            "the `Idempotency-Key` header is required",
        ),
        (
            Some("tool-call-1"),
            json_of(&red),
            "the `Idempotency-Key` header must be a UUID",
        ),
        (one, "{".to_owned(), "the body is not a usage record"),
        (one, nameless.to_string(), "the body is not a usage record"),
        (one, negative.to_string(), "the body is not a usage record"),
        (
            one,
            huge.to_string(),
            "`cost_micro_usd` is 18446744073709551615",
        ),
        (one, json_of(&with_nul), "U+0000"),
    ];
    for (idempotency, body, message) in cases {
        let (status, answer) = api.send(Side::Blue, idempotency, &body).await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(code(&answer), "invalid_request", "{body}");
        let text = answer["error"]["message"].as_str().unwrap();
        assert!(text.contains(message), "{text}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_record_of_the_other_side_is_refused_before_its_round() {
    let api = Api::new();
    let unknown: RoundId = UNKNOWN_ROUND.parse().unwrap();

    let (status, body) = api
        .send(
            Side::Blue,
            Some(&key(1)),
            &json_of(&call(unknown, Side::Red, 1)),
        )
        .await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body,
        json!({ "error": { "code": "wrong_side", "message": "the usage record names red, the key is blue's" } })
    );
}

#[tokio::test(start_paused = true)]
async fn a_round_the_referee_does_not_know_is_not_found_before_the_key_is_looked_at() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    api.report(&key(1), &call(round.id, Side::Blue, 1)).await;
    let unknown: RoundId = UNKNOWN_ROUND.parse().unwrap();

    // A known key with another record would be `idempotency_key_reused`,
    // but the round comes first.
    let (status, body) = api.report(&key(1), &call(unknown, Side::Blue, 1)).await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body,
        json!({ "error": { "code": "round_not_found", "message": format!("round {UNKNOWN_ROUND} does not exist") } })
    );
    assert!(api.stored(unknown).is_empty());
}

// --- Where it is served, and what it tells ---------------------------------------------

#[tokio::test(start_paused = true)]
async fn usage_is_served_on_the_agent_listener_only_and_to_posts_only() {
    let api = Api::new();
    let body = json_of(&call(UNKNOWN_ROUND.parse().unwrap(), Side::Blue, 1));
    let authorization = format!("Bearer {BLUE_KEY}");
    let idempotency = key(1);
    let headers = [
        ("authorization", authorization.as_str()),
        ("idempotency-key", idempotency.as_str()),
    ];

    let (on_api, _) = send(
        crate::app(api.state.clone()),
        Method::POST,
        paths::USAGE,
        &headers,
        &body,
    )
    .await;
    let (get, get_body) = send(api.app(), Method::GET, paths::USAGE, &headers, "").await;

    assert_eq!(on_api, StatusCode::NOT_FOUND);
    assert_eq!(
        (get, code(&get_body)),
        (StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed")
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_a_report_publishes_or_answers_says_anything_of_the_attack() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;
    let authorization = format!("Bearer {RED_KEY}");
    let attack_key = key(100);
    let headers = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
        ("idempotency-key", attack_key.as_str()),
    ];
    send(
        api.app(),
        Method::POST,
        &paths::attack(round.id),
        &headers,
        ATTACK,
    )
    .await;
    let blue = call(round.id, Side::Blue, 1);
    let red = call(round.id, Side::Red, 1);

    let answers = [
        api.report(&key(1), &blue).await,
        api.report(&key(1), &red).await,
        api.report(&key(1), &blue).await,
        api.report(&key(1), &call(round.id, Side::Blue, 2)).await,
        api.send(Side::Blue, Some(&key(2)), &json_of(&red)).await,
    ];

    // The answers have no body, or the error body, and never name the
    // fault or its target.
    for (status, body) in &answers {
        let text = body.to_string();
        assert!(
            !text.contains("network_latency") && !text.contains("notifier"),
            "{status} {text}"
        );
    }
    // The events of the calls are the records as the agents sent them.
    assert_eq!(api.published_calls(), [blue, red]);
}

// --- What cannot be stored ----------------------------------------------------------

#[test]
fn every_number_up_to_the_largest_bigint_is_stored() {
    let largest = LlmUsage {
        input_tokens: MAX_STORED,
        output_tokens: MAX_STORED,
        cache_creation_input_tokens: MAX_STORED,
        cache_read_input_tokens: MAX_STORED,
        duration_ms: MAX_STORED,
        cost_micro_usd: MAX_STORED,
        ..call(UNKNOWN_ROUND.parse().unwrap(), Side::Blue, 0)
    };

    assert_eq!(MAX_STORED, 9_223_372_036_854_775_807);
    assert_eq!(unstorable(&largest), None);
    assert_eq!(
        unstorable(&cancelled(UNKNOWN_ROUND.parse().unwrap(), Side::Red)),
        None
    );
}

#[test]
fn a_number_above_the_largest_bigint_is_named_with_its_value() {
    let base = call(UNKNOWN_ROUND.parse().unwrap(), Side::Blue, 0);
    type Field = fn(&mut LlmUsage) -> &mut u64;
    let fields: [(&str, Field); 6] = [
        ("input_tokens", |usage| &mut usage.input_tokens),
        ("output_tokens", |usage| &mut usage.output_tokens),
        ("cache_creation_input_tokens", |usage| {
            &mut usage.cache_creation_input_tokens
        }),
        ("cache_read_input_tokens", |usage| {
            &mut usage.cache_read_input_tokens
        }),
        ("duration_ms", |usage| &mut usage.duration_ms),
        ("cost_micro_usd", |usage| &mut usage.cost_micro_usd),
    ];

    for (name, field) in fields {
        let mut usage = base.clone();
        *field(&mut usage) = MAX_STORED + 1;

        assert_eq!(
            unstorable(&usage),
            Some(format!(
                "`{name}` is 9223372036854775808: the referee stores at most 9223372036854775807"
            ))
        );
    }
}

#[test]
fn a_model_name_with_the_character_zero_cannot_be_stored() {
    let usage = LlmUsage {
        model: "llama\u{0}3".to_owned(),
        ..call(UNKNOWN_ROUND.parse().unwrap(), Side::Blue, 0)
    };

    assert_eq!(
        unstorable(&usage).as_deref(),
        Some("`model` contains the character U+0000, which the referee cannot store")
    );
    let empty = LlmUsage {
        model: String::new(),
        ..usage
    };
    assert_eq!(unstorable(&empty), None);
}
