//! The text endpoint over HTTP, on an engine on fakes and Tokio's paused
//! clock: who may send, the numbering, the limits, the phases, and Red's
//! reasoning kept off the live stream until its round is over.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, BodyDataStream};
use axum::http::{Method, Request, StatusCode};
use chrono::TimeDelta;
use common::agent_api::paths;
use common::{Event, EventPayload, Phase, Round, RoundId, Side};
use futures::StreamExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use super::{current_round_takes_text, MAX_CHUNK_BYTES};
use crate::bus::testing::{at, finished, phase, round_id};
use crate::bus::{EventBus, MemoryEventStore};
use crate::engine::{RequestError, Snapshot};
use crate::state::AppState;
use crate::test_support::{idle_engine, send, state_with_engine, BLUE_KEY, RED_KEY};

/// Longer than a round, on the paused clock.
const DEADLINE: Duration = Duration::from_secs(3_600);

const ATTACK_KEY: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d03";
const DIAGNOSIS_KEY: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d04";
const ATTACK: &str = r#"{ "kind": "network_latency", "target": "notifier", "intensity": 600, "justification": "Blue missed two network faults out of six." }"#;
const CORRECT: &str = r#"{ "service": "notifier", "kind": "network_latency" }"#;

struct Api {
    state: AppState,
    store: Arc<MemoryEventStore>,
}

impl Api {
    fn new() -> Self {
        let (events, store) = EventBus::in_memory();
        Self {
            state: state_with_engine(events.clone(), idle_engine(events)),
            store,
        }
    }

    async fn post(
        &self,
        path: &str,
        key: &str,
        idempotency: Option<&str>,
        body: &str,
    ) -> (StatusCode, Value) {
        let authorization = format!("Bearer {key}");
        let mut headers = vec![
            ("authorization", authorization.as_str()),
            ("content-type", "application/json"),
        ];
        if let Some(idempotency) = idempotency {
            headers.push(("idempotency-key", idempotency));
        }
        let app = crate::agents_app(self.state.clone());
        send(app, Method::POST, path, &headers, body).await
    }

    /// Sends chunk `seq` holding `text` for `round`, with `key`.
    async fn chunk(&self, round: RoundId, key: &str, seq: u64, text: &str) -> (StatusCode, Value) {
        let body = json!({ "seq": seq, "text": text }).to_string();
        self.post(&paths::text(round), key, None, &body).await
    }

    /// Starts a tournament and waits for its round to be in `phase`.
    async fn round_in(&self, phase: Phase) -> Round {
        let config = common::read_api::TournamentConfig::new(
            common::read_api::RedPlayer::Random { seed: Some(1) },
            common::read_api::BluePlayer::Runbook,
        );
        self.state.engine.create_tournament(config).await.unwrap();
        self.wait_for(phase).await
    }

    async fn wait_for(&self, phase: Phase) -> Round {
        let mut changes = self.state.engine.subscribe();
        tokio::time::timeout(DEADLINE, async move {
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

    /// The text of `side` the event store holds, joined.
    fn stored_text(&self, side: Side) -> String {
        self.store
            .events()
            .iter()
            .filter_map(|event| text_of(event, side))
            .collect()
    }

    /// The live stream from its first event, as a spectator gets it.
    async fn spectator(&self) -> Spectator {
        let request = Request::builder()
            .method(Method::GET)
            .uri("/api/live?after=0")
            .body(Body::empty())
            .unwrap();
        let response = crate::app(self.state.clone())
            .oneshot(request)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        Spectator {
            body: response.into_body().into_data_stream(),
            buffer: String::new(),
        }
    }
}

/// A response of `GET /api/live` being read.
struct Spectator {
    body: BodyDataStream,
    buffer: String,
}

impl Spectator {
    /// The events received until one for which `last` holds, that one
    /// included; heartbeats skipped.
    async fn until(&mut self, mut last: impl FnMut(&Event) -> bool) -> Vec<Event> {
        let mut events = Vec::new();
        loop {
            while let Some(end) = self.buffer.find("\n\n") {
                let message: String = self.buffer.drain(..end + 2).collect();
                if message.starts_with("event: ping") {
                    continue;
                }
                let Some(data) = message.lines().find_map(|line| line.strip_prefix("data: "))
                else {
                    continue;
                };
                let event: Event = serde_json::from_str(data).unwrap();
                let done = last(&event);
                events.push(event);
                if done {
                    return events;
                }
            }
            let chunk = tokio::time::timeout(DEADLINE, self.body.next())
                .await
                .expect("the stream sent nothing")
                .expect("the stream ended")
                .unwrap();
            self.buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }
}

fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or_default()
}

fn text_of(event: &Event, side: Side) -> Option<&str> {
    match &event.payload {
        EventPayload::AgentText(text) if text.side == side => Some(text.text.as_str()),
        _ => None,
    }
}

fn is_red_text(event: &Event) -> bool {
    text_of(event, Side::Red).is_some()
}

fn ack(last_seq: u64) -> (StatusCode, Value) {
    (StatusCode::OK, json!({ "last_seq": last_seq }))
}

// --- Numbering -----------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn each_side_numbers_its_chunks_and_a_repeat_or_a_late_chunk_is_dropped() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;

    let answers = [
        api.chunk(round.id, BLUE_KEY, 1, "The p95 ").await,
        // Sent twice: dropped, and answered as the first time.
        api.chunk(round.id, BLUE_KEY, 1, "The p95 ").await,
        api.chunk(round.id, BLUE_KEY, 2, "is high. ").await,
        // Chunk 3 was given up on: the gap is accepted.
        api.chunk(round.id, BLUE_KEY, 4, "Which service?").await,
        // Chunk 3 after all, too late.
        api.chunk(round.id, BLUE_KEY, 3, "lost").await,
        // Red numbers its own chunks, without an idempotency key either.
        api.chunk(round.id, RED_KEY, 1, "Blue is slow on the network.")
            .await,
    ];

    assert_eq!(answers, [ack(1), ack(1), ack(2), ack(4), ack(4), ack(1)]);
    api.state.events.flush().await.unwrap();
    assert_eq!(
        api.stored_text(Side::Blue),
        "The p95 is high. Which service?"
    );
    // Red's waits for the end of the round.
    assert_eq!(api.stored_text(Side::Red), "");
}

// --- Requests that cannot be read -----------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_chunk_that_cannot_be_read_is_an_invalid_request_and_takes_no_number() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;
    let path = paths::text(round.id);
    // Two bytes per character: one byte too many.
    let too_long = "é".repeat(MAX_CHUNK_BYTES / 2) + "x";

    let cases = [
        (
            path.clone(),
            json!({ "seq": 1, "text": too_long }).to_string(),
        ),
        (path.clone(), json!({ "seq": 0, "text": "x" }).to_string()),
        (path.clone(), json!({ "seq": 1, "text": "" }).to_string()),
        (path.clone(), json!({ "seq": -1, "text": "x" }).to_string()),
        (path.clone(), json!({ "text": "no number" }).to_string()),
        (path.clone(), json!({ "seq": 1 }).to_string()),
        (path.clone(), "not json".to_owned()),
        (
            "/agents/rounds/not-a-uuid/text".to_owned(),
            json!({ "seq": 1, "text": "x" }).to_string(),
        ),
    ];
    let mut messages = Vec::new();
    for (path, body) in cases {
        let (status, answer) = api.post(&path, RED_KEY, None, &body).await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{path} {body:.80}");
        assert_eq!(code(&answer), "invalid_request", "{path} {body:.80}");
        messages.push(answer["error"]["message"].as_str().unwrap().to_owned());
    }

    assert_eq!(
        messages[0],
        format!(
            "a text chunk holds at most {MAX_CHUNK_BYTES} bytes of text; this one holds {}",
            MAX_CHUNK_BYTES + 1
        )
    );
    for message in &messages[1..3] {
        assert_eq!(
            message,
            "a text chunk needs a `seq` from 1 and a `text` that is not empty"
        );
    }
    // The largest chunk goes through, as number 1: no refusal took it.
    let largest = "é".repeat(MAX_CHUNK_BYTES / 2);
    assert_eq!(api.chunk(round.id, RED_KEY, 1, &largest).await, ack(1));
}

#[tokio::test]
async fn the_key_is_checked_before_the_chunk_is_read() {
    let api = Api::new();
    let path = paths::text(round_id(1));

    for headers in [vec![], vec![("authorization", "Bearer nope")]] {
        let (status, body) = send(
            crate::agents_app(api.state.clone()),
            Method::POST,
            &path,
            &headers,
            "not json",
        )
        .await;

        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(code(&body), "unauthorized");
    }
}

#[tokio::test]
async fn only_the_agent_listener_serves_the_text_route() {
    let api = Api::new();
    let authorization = format!("Bearer {BLUE_KEY}");

    let (status, body) = send(
        crate::app(api.state.clone()),
        Method::POST,
        &paths::text(round_id(1)),
        &[("authorization", &authorization)],
        r#"{ "seq": 1, "text": "x" }"#,
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(code(&body), "not_found");
}

// --- Phases --------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn text_is_taken_in_every_phase_until_the_round_is_finished() {
    let api = Api::new();
    let round = api.round_in(Phase::Open).await;
    assert_eq!(api.chunk(round.id, BLUE_KEY, 1, "open ").await, ack(1));

    api.wait_for(Phase::Attack).await;
    assert_eq!(api.chunk(round.id, BLUE_KEY, 2, "attack ").await, ack(2));
    assert_eq!(api.chunk(round.id, RED_KEY, 1, "attack ").await, ack(1));

    let (status, _) = api
        .post(&paths::attack(round.id), RED_KEY, Some(ATTACK_KEY), ATTACK)
        .await;
    assert_eq!(status, StatusCode::OK);
    api.wait_for(Phase::InProgress).await;
    assert_eq!(
        api.chunk(round.id, BLUE_KEY, 3, "in_progress ").await,
        ack(3)
    );
    assert_eq!(
        api.chunk(round.id, RED_KEY, 2, "in_progress ").await,
        ack(2)
    );

    let (status, _) = api
        .post(
            &paths::diagnosis(round.id),
            BLUE_KEY,
            Some(DIAGNOSIS_KEY),
            CORRECT,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    api.wait_for(Phase::Recovering).await;
    assert_eq!(api.chunk(round.id, BLUE_KEY, 4, "recovering").await, ack(4));
    assert_eq!(api.chunk(round.id, RED_KEY, 3, "recovering").await, ack(3));

    api.wait_for(Phase::Finished).await;
    for (key, seq) in [(BLUE_KEY, 5), (RED_KEY, 4), (BLUE_KEY, 4)] {
        // A new chunk, and a repeat of an accepted one, alike.
        let (status, body) = api.chunk(round.id, key, seq, "too late").await;

        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body,
            json!({ "error": { "code": "round_finished", "message": "round 1 is finished" } })
        );
    }
    assert_eq!(
        api.stored_text(Side::Blue),
        "open attack in_progress recovering"
    );
    assert_eq!(api.stored_text(Side::Red), "attack in_progress recovering");
}

fn shown(phase: Phase) -> Round {
    let mut round = match finished(3) {
        EventPayload::RoundFinished(round) => round,
        _ => unreachable!(),
    };
    round.id = round_id(1);
    round.phase = phase;
    round
}

#[test]
fn the_round_being_played_takes_text_until_the_deadline_of_its_phase() {
    let deadline = at("2026-12-07T14:52:00Z");
    let snapshot = Snapshot {
        round: Some(shown(Phase::InProgress)),
        phase_deadline: Some(deadline),
        ..Snapshot::default()
    };
    let before = deadline - TimeDelta::microseconds(1);

    assert!(matches!(
        current_round_takes_text(&snapshot, round_id(1), before),
        Some(Ok(()))
    ));
    // From the deadline on, whether the engine ended the phase or not.
    for now in [deadline, deadline + TimeDelta::seconds(5)] {
        let Some(Err(RequestError::RoundFinished(message))) =
            current_round_takes_text(&snapshot, round_id(1), now)
        else {
            panic!("the round still takes text at {now}");
        };
        assert_eq!(
            message,
            "round 3 is finished: its phase `in_progress` has passed its deadline"
        );
    }
    // Another round, or none at all: not for the status to say.
    assert!(current_round_takes_text(&snapshot, round_id(2), before).is_none());
    assert!(current_round_takes_text(&Snapshot::default(), round_id(1), before).is_none());
}

#[test]
fn a_finished_round_and_a_round_that_is_not_played_take_no_text() {
    let now = at("2026-12-07T14:52:00Z");
    let over = Snapshot {
        round: Some(shown(Phase::Finished)),
        ..Snapshot::default()
    };
    // Shown after a restart, its tournament stopped: no deadline.
    let stale = Snapshot {
        round: Some(shown(Phase::Attack)),
        ..Snapshot::default()
    };

    let Some(Err(RequestError::RoundFinished(finished))) =
        current_round_takes_text(&over, round_id(1), now)
    else {
        panic!("a finished round takes text");
    };
    let Some(Err(RequestError::RoundFinished(stopped))) =
        current_round_takes_text(&stale, round_id(1), now)
    else {
        panic!("a round that is not played takes text");
    };

    assert_eq!(finished, "round 3 is finished");
    assert_eq!(
        stopped,
        "round 3 is finished: its phase `attack` has passed its deadline"
    );
}

// --- Secrecy --------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn red_reasoning_reaches_the_spectators_only_once_its_round_is_over() {
    let api = Api::new();
    let mut spectator = api.spectator().await;
    let round = api.round_in(Phase::Attack).await;

    // Red thinks aloud, then attacks.
    let red = [
        "I will slow the notifier down: ",
        "Blue missed two network faults out of six.",
    ];
    for (seq, text) in (1..).zip(red) {
        assert_eq!(api.chunk(round.id, RED_KEY, seq, text).await, ack(seq));
        // Each chunk in a window of its own.
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    let (status, _) = api
        .post(&paths::attack(round.id), RED_KEY, Some(ATTACK_KEY), ATTACK)
        .await;
    assert_eq!(status, StatusCode::OK);
    // Blue investigates, then finds it.
    assert_eq!(
        api.chunk(round.id, BLUE_KEY, 1, "The notifier is slow.")
            .await,
        ack(1)
    );
    let (status, _) = api
        .post(
            &paths::diagnosis(round.id),
            BLUE_KEY,
            Some(DIAGNOSIS_KEY),
            CORRECT,
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // The round is not over: the table, the only source of the stream,
    // holds Blue's text and nothing of Red's, and so does what the spectator
    // received.
    let stored = api.store.events();
    assert!(!stored.iter().any(is_red_text), "{stored:#?}");
    assert_eq!(api.stored_text(Side::Blue), "The notifier is slow.");
    let newest = stored.last().unwrap().seq;
    let during = spectator.until(|event| event.seq == newest).await;
    assert!(!during.iter().any(is_red_text), "{during:#?}");

    api.wait_for(Phase::Finished).await;
    let after = spectator
        .until(|event| matches!(event.payload, EventPayload::RoundFinished(_)))
        .await;
    let received: Vec<Event> = during.into_iter().chain(after).collect();

    // Every event once, in order.
    let seqs: Vec<u64> = received.iter().map(|event| event.seq).collect();
    let count = u64::try_from(received.len()).unwrap();
    assert_eq!(seqs, (1..=count).collect::<Vec<_>>());
    assert_eq!(received, api.store.events()[..received.len()]);
    // Red's reasoning comes whole, right before the round ends, so the
    // reveal of the web client has all of it.
    let end = received
        .iter()
        .position(|event| event.payload == phase(Phase::Finished))
        .unwrap();
    let first = received.iter().position(is_red_text).unwrap();
    assert!(received[first..end].iter().all(is_red_text));
    let revealed: String = received[first..end]
        .iter()
        .filter_map(|event| text_of(event, Side::Red))
        .collect();
    assert_eq!(revealed, red.concat());
    assert!(received[end..]
        .iter()
        .any(|event| matches!(event.payload, EventPayload::RoundFinished(_))));
}
