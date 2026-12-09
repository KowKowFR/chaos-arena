//! `GET /api/live` end to end: a real server on a local port, an HTTP client
//! that reads the response as it comes and decodes it as Server-Sent Events,
//! and events published through the bus while it reads.
//!
//! Every scenario runs twice:
//!
//! - `memory::*`: on the in-memory event store, on every machine;
//! - `postgres::*`: on the `events` table of a real PostgreSQL, in a schema
//!   of its own (see `support`). Skipped with a message when `DATABASE_URL`
//!   is not set, except in CI where that is a failure.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::BTreeMap;
use std::env::VarError;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use common::{
    AgentText, Attack, DiagnosisOutcome, Event, EventPayload, FaultKind, GradedDiagnosis, LlmUsage,
    Phase, PhaseChange, Round, RoundId, Score, ScoreUpdate, Service, Side, SloSample, Timestamp,
    ToolCall, ToolCallId, ToolName, ToolResult, ToolVerdict, TournamentId,
};
use referee::bus::{EventBus, EventStore, MemoryEventStore, PgEventStore, PublishError, Settings};
use referee::db::{self, rounds, tournaments};
use referee::{server, AppState, Config};
use serde_json::json;
use sqlx::types::Uuid;
use sqlx::PgPool;
use support::TestDb;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::timeout;

const DEADLINE: Duration = Duration::from_secs(30);

const TOURNAMENT: TournamentId =
    TournamentId(Uuid::from_u128(0x0193_a0c2_7d1e_7b3a_9c4f_0000_0000_0000));

/// Small pages and a small channel, so that every scenario crosses page
/// boundaries and the fast ones overflow the channel.
fn small() -> Settings {
    Settings {
        broadcast_capacity: 8,
        replay_page: 5,
        ..Settings::default()
    }
}

fn round_id(number: u32) -> RoundId {
    RoundId(Uuid::from_u128(
        0x0193_a0c2_7d1e_7b3a_9c4f_0001_0000_0000 + u128::from(number),
    ))
}

fn now() -> Timestamp {
    Timestamp::from(std::time::SystemTime::now())
}

fn round(number: u32, phase: Phase) -> Round {
    let finished = phase == Phase::Finished;
    Round {
        id: round_id(number),
        tournament_id: TOURNAMENT,
        number,
        phase,
        score: Score { red: 15, blue: 40 },
        winner: finished.then_some(Side::Blue),
        opened_at: "2026-12-07T14:45:00.250Z".parse().unwrap(),
        finished_at: finished.then(|| "2026-12-07T14:55:00.123456Z".parse().unwrap()),
    }
}

fn phase(phase: Phase) -> EventPayload {
    EventPayload::RoundPhase(PhaseChange { phase })
}

fn text(side: Side, text: &str) -> EventPayload {
    EventPayload::AgentText(AgentText {
        side,
        text: text.to_owned(),
    })
}

fn tool_call(n: u128) -> EventPayload {
    EventPayload::ToolCall(ToolCall {
        id: ToolCallId(Uuid::from_u128(n)),
        side: Side::Blue,
        tool: ToolName::Pods,
        args: json!({ "service": "tasks" }).as_object().cloned().unwrap(),
        verdict: ToolVerdict::Allowed,
    })
}

/// One payload of each of the ten kinds, for round `number`.
fn every_kind(number: u32) -> Vec<EventPayload> {
    vec![
        EventPayload::RoundOpened(round(number, Phase::Open)),
        phase(Phase::Attack),
        EventPayload::RedAttack(Attack {
            kind: FaultKind::PacketLoss,
            target: Service::Notifier,
            intensity: Some(30),
            justification: "Blue often blames the wrong service.".to_owned(),
            second: None,
        }),
        text(
            Side::Blue,
            "The p95 is above 300 ms.\nWhich service is slow?",
        ),
        tool_call(1),
        EventPayload::ToolResult(ToolResult {
            call_id: ToolCallId(Uuid::from_u128(1)),
            output: "graded".to_owned(),
            is_error: false,
            diagnosis: Some(GradedDiagnosis {
                diagnosis: common::Diagnosis {
                    service: Service::Tasks,
                    kind: FaultKind::PacketLoss,
                },
                outcome: DiagnosisOutcome::Partial,
                attempt: 1,
                attempts_left: 2,
            }),
        }),
        EventPayload::LlmUsage(LlmUsage {
            round_id: round_id(number),
            side: Side::Red,
            model: "claude-sonnet-5-5".to_owned(),
            input_tokens: 2210,
            output_tokens: 180,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 1800,
            duration_ms: 1840,
            cost_micro_usd: 6220,
        }),
        EventPayload::SloSample(SloSample {
            gateway_error_rate: Some(0.041),
            gateway_latency_p95_ms: Some(660.25),
            // Numbers PostgreSQL prints differently from serde.
            service_latency_p95_ms: BTreeMap::from([
                (Service::Gateway, 12_092_098_669_875.273),
                (Service::Tasks, 9.860_071_001_441_206e-14),
            ]),
        }),
        EventPayload::ScoreUpdated(ScoreUpdate {
            round: Score { red: 5, blue: -20 },
            tournament: Score {
                red: 417,
                blue: 558,
            },
        }),
        EventPayload::RoundFinished(round(number, Phase::Finished)),
    ]
}

fn seqs(events: &[Event]) -> Vec<u64> {
    events.iter().map(|event| event.seq).collect()
}

fn range(first: u64, last: u64) -> Vec<u64> {
    (first..=last).collect()
}

// --- the server ------------------------------------------------------------

enum Backend {
    Memory(Arc<MemoryEventStore>),
    Postgres(TestDb, PgPool),
}

/// A referee serving on a local port, on one of the two event stores.
struct Harness {
    addr: SocketAddr,
    bus: EventBus,
    backend: Backend,
    stop: std::sync::Mutex<Option<oneshot::Sender<()>>>,
    server: tokio::sync::Mutex<Option<JoinHandle<std::io::Result<()>>>>,
    http: reqwest::Client,
}

impl Harness {
    async fn memory(settings: Settings) -> Self {
        let (bus, store) = EventBus::in_memory_with(settings);
        let url = "postgres://arena:arena@127.0.0.1:5432/arena";
        let pool = db::connect_lazy(&url.parse().unwrap()).unwrap();
        Self::start(bus, pool, url, Backend::Memory(store)).await
    }

    /// `None` when the test must be skipped: no `DATABASE_URL` outside CI.
    async fn postgres(settings: Settings) -> Option<Self> {
        let (test_db, pool) = TestDb::migrated().await?;
        tournaments::insert(&pool, TOURNAMENT, &json!({ "rounds": 3 }))
            .await
            .unwrap();
        for number in 1..=3 {
            rounds::insert(&pool, &round(number, Phase::Open))
                .await
                .unwrap();
        }
        let store: Arc<dyn EventStore> = Arc::new(PgEventStore::new(pool.clone()));
        let bus = EventBus::start(store, settings);
        let url = test_db.url().to_owned();
        Some(Self::start(bus, pool.clone(), &url, Backend::Postgres(test_db, pool)).await)
    }

    /// Serves the application the way `main` does.
    async fn start(bus: EventBus, pool: PgPool, database_url: &str, backend: Backend) -> Self {
        let config = Config::from_lookup(|name| match name {
            "DATABASE_URL" => Ok(database_url.to_owned()),
            _ => Err(VarError::NotPresent),
        })
        .unwrap();
        let engine = support::idle_engine(bus.clone()).await;
        let app = referee::app(AppState::new(config, pool, bus.clone(), engine));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let shutdown = server::closing_streams(
            async {
                let _ = stopped.await;
            },
            bus.clone(),
        );
        let server = tokio::spawn(server::serve(listener, app, shutdown));

        Self {
            addr,
            bus,
            backend,
            stop: std::sync::Mutex::new(Some(stop)),
            server: tokio::sync::Mutex::new(Some(server)),
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }

    async fn publish(&self, number: u32, payload: EventPayload) -> Event {
        timeout(DEADLINE, self.bus.publish(round_id(number), now(), payload))
            .await
            .expect("the bus did not answer")
            .unwrap()
    }

    /// Publishes `count` phase changes of round `number`.
    async fn publish_many(&self, number: u32, count: usize) -> Vec<Event> {
        let mut events = Vec::new();
        for _ in 0..count {
            events.push(self.publish(number, phase(Phase::InProgress)).await);
        }
        events
    }

    /// Everything the store holds, read the way the endpoint reads it.
    async fn stored(&self) -> Vec<Event> {
        match &self.backend {
            Backend::Memory(store) => store.events(),
            Backend::Postgres(_, pool) => db::events::list_after(pool, 0, 1_000_000).await.unwrap(),
        }
    }

    /// What `main` does on SIGTERM. Returns once the server has stopped.
    async fn shut_down(&self) {
        if let Some(stop) = self.stop.lock().unwrap().take() {
            let _ = stop.send(());
        }
        if let Some(server) = self.server.lock().await.take() {
            timeout(DEADLINE, server)
                .await
                .expect("the server did not stop: an open stream held it")
                .unwrap()
                .unwrap();
        }
    }

    async fn stop(self) {
        self.shut_down().await;
        self.bus.shutdown().await;
        if let Backend::Postgres(test_db, pool) = self.backend {
            pool.close().await;
            test_db.drop().await;
        }
    }

    async fn get(&self, query: &str, last_event_id: Option<&str>) -> reqwest::Response {
        let mut request = self
            .http
            .get(format!("http://{}/api/live{query}", self.addr));
        if let Some(id) = last_event_id {
            request = request.header("Last-Event-ID", id);
        }
        // `send` returns when the response head is there.
        timeout(DEADLINE, request.send())
            .await
            .expect("no response head: the headers were not sent at once")
            .unwrap()
    }

    /// Opens the stream and checks that the answer is an event stream.
    async fn connect(&self, query: &str, last_event_id: Option<&str>) -> Sse {
        let response = self.get(query, last_event_id).await;
        assert_eq!(response.status(), 200, "{query}");
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        Sse {
            response,
            buffer: Vec::new(),
        }
    }
}

// --- the client ------------------------------------------------------------

/// One message of the stream, as `EventSource` would dispatch it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Message {
    id: Option<String>,
    /// The SSE event name; `None` is a plain `message`.
    event: Option<String>,
    data: String,
}

/// A response being read as Server-Sent Events.
struct Sse {
    response: reqwest::Response,
    buffer: Vec<u8>,
}

impl Sse {
    /// The next message; `None` when the server ended the response.
    async fn next_message(&mut self) -> Option<Message> {
        timeout(DEADLINE, self.read_message())
            .await
            .expect("the stream sent nothing")
    }

    /// Waits for a message as long as it takes.
    async fn read_message(&mut self) -> Option<Message> {
        loop {
            while let Some(end) = self.buffer.windows(2).position(|pair| pair == b"\n\n") {
                let block: Vec<u8> = self.buffer.drain(..end + 2).collect();
                let block = std::str::from_utf8(&block[..end]).unwrap();
                if let Some(message) = parse_block(block) {
                    return Some(message);
                }
            }
            let chunk = self
                .response
                .chunk()
                .await
                .expect("the connection broke instead of ending");
            match chunk {
                Some(bytes) => self.buffer.extend_from_slice(&bytes),
                None => {
                    assert!(
                        self.buffer.is_empty(),
                        "the response ended inside a message"
                    );
                    return None;
                }
            }
        }
    }

    /// The next event with the exact text of its `data`, heartbeats skipped;
    /// `None` when the server ended the response.
    async fn next_raw(&mut self) -> Option<(Event, String)> {
        // One deadline for the event: heartbeats must not keep a test that
        // waits for an event that never comes alive.
        let message = timeout(DEADLINE, async {
            loop {
                let message = self.read_message().await?;
                if message.event.as_deref() != Some("ping") {
                    return Some(message);
                }
                assert_eq!(message.id, None, "a heartbeat must not move the position");
            }
        })
        .await
        .expect("no event came")?;

        assert_eq!(message.event, None, "{message:?}");
        let event: Event = serde_json::from_str(&message.data)
            .unwrap_or_else(|error| panic!("not an event ({error}): {}", message.data));
        assert_eq!(message.id, Some(event.seq.to_string()));
        Some((event, message.data))
    }

    async fn next_event(&mut self) -> Event {
        self.next_raw().await.expect("the stream ended").0
    }

    async fn events(&mut self, count: usize) -> Vec<Event> {
        let mut events = Vec::with_capacity(count);
        for _ in 0..count {
            events.push(self.next_event().await);
        }
        events
    }

    /// Reads up to the event numbered `last`.
    async fn events_until(&mut self, last: u64) -> Vec<Event> {
        let mut events = Vec::new();
        loop {
            let event = self.next_event().await;
            let seq = event.seq;
            events.push(event);
            if seq >= last {
                return events;
            }
        }
    }
}

/// Parses the lines between two blank lines; `None` for a block that holds
/// only comments, which a client ignores.
fn parse_block(block: &str) -> Option<Message> {
    let mut message = Message {
        id: None,
        event: None,
        data: String::new(),
    };
    let mut data: Option<Vec<&str>> = None;
    for line in block.split('\n') {
        assert!(!line.contains('\r'), "{block:?}");
        if line.starts_with(':') {
            continue;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "id" => message.id = Some(value.to_owned()),
            "event" => message.event = Some(value.to_owned()),
            "data" => data.get_or_insert_with(Vec::new).push(value),
            other => panic!("unexpected field {other:?} in {block:?}"),
        }
    }
    // Without a `data` line nothing is dispatched.
    message.data = data?.join("\n");
    Some(message)
}

// --- scenarios -------------------------------------------------------------

async fn answers_at_once_then_sends_each_event_as_one_message(h: &Harness) {
    // Nothing is stored and nothing happens: the answer must not wait.
    let response = h.get("", None).await;
    assert_eq!(response.status(), 200);
    let headers = response.headers();
    assert_eq!(headers["content-type"], "text/event-stream");
    assert_eq!(headers["cache-control"], "no-cache, no-transform");
    assert_eq!(headers["x-accel-buffering"], "no");
    assert!(!headers.contains_key("content-encoding"));
    assert!(!headers.contains_key("content-length"));
    let mut client = Sse {
        response,
        buffer: Vec::new(),
    };

    let opened = h
        .publish(1, EventPayload::RoundOpened(round(1, Phase::Open)))
        .await;
    let message = client.next_message().await.unwrap();

    assert_eq!(message.id, Some(opened.seq.to_string()));
    assert_eq!(message.event, None);
    assert_eq!(message.data, serde_json::to_string(&opened).unwrap());
    assert_eq!(
        serde_json::from_str::<Event>(&message.data).unwrap(),
        opened
    );
}

async fn every_kind_of_event_is_the_same_live_and_replayed(h: &Harness) {
    let mut live = h.connect("?after=0", None).await;
    let mut published = Vec::new();
    for payload in every_kind(1) {
        published.push(h.publish(1, payload).await);
    }

    let mut live_data = Vec::new();
    let mut live_events = Vec::new();
    for _ in 0..published.len() {
        let (event, data) = live.next_raw().await.unwrap();
        live_events.push(event);
        live_data.push(data);
    }
    let mut replay = h.connect("?after=0", None).await;
    let mut replayed_data = Vec::new();
    for _ in 0..published.len() {
        replayed_data.push(replay.next_raw().await.unwrap().1);
    }

    assert_eq!(live_events, published);
    assert_eq!(seqs(&published), range(1, 10));
    // Byte for byte: a client cannot tell a replay from the live stream.
    assert_eq!(replayed_data, live_data);
    assert_eq!(h.stored().await, published);
}

async fn without_a_cursor_starts_at_the_opening_of_the_round_being_played(h: &Harness) {
    // Round 1 was played to its end, round 2 is in progress.
    for payload in every_kind(1) {
        h.publish(1, payload).await;
    }
    let opened = h
        .publish(2, EventPayload::RoundOpened(round(2, Phase::Open)))
        .await;
    h.publish(2, phase(Phase::Attack)).await;
    h.bus
        .text(round_id(2), Side::Blue, "The p95 is above 300 ms.")
        .await
        .unwrap();
    let newest = h.publish(2, phase(Phase::InProgress)).await;
    assert_eq!((opened.seq, newest.seq), (11, 14));

    let mut client = h.connect("", None).await;
    let replayed = client.events(4).await;

    assert_eq!(replayed[0], opened);
    assert_eq!(seqs(&replayed), range(11, 14));
    assert!(replayed.iter().all(|event| event.round_id == round_id(2)));
    // Then the live events.
    let next = h.publish(2, phase(Phase::Recovering)).await;
    assert_eq!(client.next_event().await, next);

    // With no round being played, the most recent one.
    let finished = h
        .publish(2, EventPayload::RoundFinished(round(2, Phase::Finished)))
        .await;
    let mut late = h.connect("", None).await;
    let replayed = late.events(6).await;
    assert_eq!(seqs(&replayed), range(11, 16));
    assert_eq!(replayed[5], finished);
}

async fn resumes_after_the_cursor_in_each_of_its_forms(h: &Harness) {
    let published = h.publish_many(1, 12).await;

    for (query, last_event_id, first) in [
        ("?after=4", None, 5),
        ("", Some("4"), 5),
        // A browser retry repeats the URL of the first connection.
        ("?after=2", Some("4"), 5),
        ("?after=4", Some("2"), 5),
        ("?after=0", None, 1),
        ("?after=11", None, 12),
    ] {
        let mut client = h.connect(query, last_event_id).await;

        let replayed = client.events(13 - first).await;

        let case = format!("{query} {last_event_id:?}");
        assert_eq!(replayed, published[first - 1..], "{case}");
    }

    // The newest event as cursor: nothing is replayed, the next one follows.
    let mut current = h.connect("?after=12", None).await;
    let mut browser = h.connect("", Some("12")).await;
    let next = h.publish(1, phase(Phase::Recovering)).await;
    assert_eq!(next.seq, 13);
    assert_eq!(current.next_event().await, next);
    assert_eq!(browser.next_event().await, next);
}

async fn a_cursor_ahead_of_the_newest_event_counts_as_none(h: &Harness) {
    h.publish_many(1, 3).await;
    let opened = h
        .publish(2, EventPayload::RoundOpened(round(2, Phase::Open)))
        .await;
    h.publish_many(2, 2).await;

    // The client kept a position from before the database was emptied.
    for (query, last_event_id) in [("?after=7", None), ("?after=5000", None), ("", Some("7"))] {
        let mut client = h.connect(query, last_event_id).await;

        let replayed = client.events(3).await;

        assert_eq!(replayed[0], opened, "{query} {last_event_id:?}");
        assert_eq!(seqs(&replayed), range(4, 6));
    }
}

async fn a_cursor_that_is_not_a_sequence_number_is_refused(h: &Harness) {
    let response = h.get("?after=last", None).await;

    assert_eq!(response.status(), 400);
    assert_eq!(response.headers()["content-type"], "application/json");
    let body: serde_json::Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
    assert_eq!(body["error"]["code"], "bad_request");
}

async fn clients_that_connect_while_events_are_published_get_no_duplicate_and_no_hole(h: &Harness) {
    const BEFORE: u64 = 40;
    const DURING: u64 = 400;
    const LAST: u64 = BEFORE + DURING + 1;
    let opened = h
        .publish(1, EventPayload::RoundOpened(round(1, Phase::Open)))
        .await;
    assert_eq!(opened.seq, 1);
    h.publish_many(1, 39).await;

    // Two publishers at once, for long enough that clients arrive meanwhile.
    let publishers: Vec<_> = [Side::Red, Side::Blue]
        .into_iter()
        .map(|side| {
            let bus = h.bus.clone();
            tokio::spawn(async move {
                for n in 0..DURING / 2 {
                    let payload = text(side, &format!("{} {n}", side.as_str()));
                    bus.publish(round_id(1), now(), payload).await.unwrap();
                    if n % 5 == 4 {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                }
            })
        })
        .collect();

    // Clients arrive all along, with each kind of position.
    let mut clients = Vec::new();
    for n in 0..15_u64 {
        let (query, first) = match n % 3 {
            0 => (String::new(), 1),
            1 => ("?after=0".to_owned(), 1),
            _ => (format!("?after={}", n * 2), n * 2 + 1),
        };
        let mut client = h.connect(&query, None).await;
        clients.push(tokio::spawn(async move {
            (first, client.events_until(LAST).await)
        }));
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    for publisher in publishers {
        timeout(DEADLINE, publisher).await.unwrap().unwrap();
    }
    let last = h
        .publish(1, EventPayload::RoundFinished(round(1, Phase::Finished)))
        .await;
    assert_eq!(last.seq, LAST);
    let stored = h.stored().await;
    assert_eq!(seqs(&stored), range(1, LAST));

    for client in clients {
        let (first, received) = timeout(DEADLINE, client).await.unwrap().unwrap();
        // Same events, same order, from where the client asked.
        let first = usize::try_from(first).unwrap();
        assert_eq!(seqs(&received), seqs(&stored[first - 1..]));
        assert_eq!(received, stored[first - 1..]);
    }
}

async fn a_client_too_slow_for_the_channel_is_served_from_the_table(h: &Harness) {
    const EVENTS: usize = 1500;
    let mut client = h.connect("?after=0", None).await;
    let first = h.publish(1, phase(Phase::Attack)).await;
    assert_eq!(client.next_event().await, first);
    let refills_before = h.bus.refills();

    // 24 MB that the client does not read: more than the sockets hold, so
    // the server stops reading the channel of 8 events and falls behind.
    let large = "x".repeat(16 * 1024);
    for _ in 0..EVENTS {
        h.publish(1, text(Side::Blue, &large)).await;
    }

    let received = client.events(EVENTS).await;
    assert_eq!(seqs(&received), range(2, EVENTS as u64 + 1));
    assert!(
        h.bus.refills() > refills_before,
        "the client never fell behind: the test proved nothing"
    );
    let last = h.publish(1, phase(Phase::Finished)).await;
    assert_eq!(client.next_event().await, last);
}

fn fast_heartbeat() -> Settings {
    Settings {
        ping_interval: Duration::from_millis(100),
        ..small()
    }
}

async fn an_idle_stream_carries_heartbeats(h: &Harness) {
    let mut client = h.connect("", None).await;

    for _ in 0..3 {
        let message = client.next_message().await.unwrap();

        assert_eq!(message.event.as_deref(), Some("ping"));
        assert_eq!(message.id, None);
    }

    // Events still get through, as plain messages.
    let event = h.publish(1, phase(Phase::Attack)).await;
    assert_eq!(client.next_event().await, event);
}

async fn text_is_batched_and_comes_before_the_event_it_announced(h: &Harness) {
    let mut client = h.connect("?after=0", None).await;

    for delta in ["I will ", "list ", "the pods."] {
        h.bus.text(round_id(1), Side::Blue, delta).await.unwrap();
    }
    let call = h.publish(1, tool_call(7)).await;

    let received = client.events(2).await;
    assert_eq!(
        received[0].payload,
        text(Side::Blue, "I will list the pods.")
    );
    assert_eq!(received[0].round_id, round_id(1));
    assert_eq!(received[1], call);
    assert_eq!(seqs(&received), [1, 2]);
    // The table and a replay hold the batch, not the deltas.
    assert_eq!(h.stored().await, received);
    let mut replay = h.connect("?after=0", None).await;
    assert_eq!(replay.events(2).await, received);

    // Left alone, text comes out when its window ends.
    h.bus
        .text(round_id(1), Side::Blue, "Which service is slow?")
        .await
        .unwrap();
    let batched = client.next_event().await;
    assert_eq!(batched.payload, text(Side::Blue, "Which service is slow?"));
}

/// The chunks of the agents' text route: numbered, the repeats dropped, and
/// batched like any text.
async fn numbered_chunks_are_streamed_once_each_in_batches(h: &Harness) {
    let mut client = h.connect("?after=0", None).await;

    for (seq, chunk) in [(1, "I will "), (2, "list "), (2, "list "), (3, "the pods.")] {
        let last = h
            .bus
            .text_chunk(round_id(1), Side::Blue, seq, chunk)
            .await
            .unwrap();
        assert_eq!(last, seq);
    }
    let call = h.publish(1, tool_call(7)).await;

    let received = client.events(2).await;
    assert_eq!(
        received[0].payload,
        text(Side::Blue, "I will list the pods.")
    );
    assert_eq!(received[1], call);
    assert_eq!(seqs(&received), [1, 2]);

    // A late chunk changes nothing; a new one comes out when its window ends.
    let late = h.bus.text_chunk(round_id(1), Side::Blue, 2, "late").await;
    assert_eq!(late.unwrap(), 3);
    let next = h.bus.text_chunk(round_id(1), Side::Blue, 5, "Done.").await;
    assert_eq!(next.unwrap(), 5);
    let batched = client.next_event().await;
    assert_eq!(batched.payload, text(Side::Blue, "Done."));
    assert_eq!(batched.seq, 3);
    let mut replay = h.connect("?after=0", None).await;
    assert_eq!(replay.events(3).await, h.stored().await);
}

fn is_red_text(event: &Event) -> bool {
    matches!(&event.payload, EventPayload::AgentText(text) if text.side == Side::Red)
}

/// Red's reasoning names its attack: it reaches neither the table nor the
/// stream before its round is over, then comes whole, right before the end,
/// with the instants Red wrote it at.
async fn red_reasoning_comes_out_only_at_the_end_of_its_round(h: &Harness) {
    let mut client = h.connect("?after=0", None).await;
    let opened = h
        .publish(1, EventPayload::RoundOpened(round(1, Phase::Open)))
        .await;
    for delta in ["I will slow the notifier down: ", "Blue misses latency."] {
        h.bus.text(round_id(1), Side::Red, delta).await.unwrap();
        // A window each.
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    h.bus
        .text(round_id(1), Side::Blue, "Nothing yet.")
        .await
        .unwrap();
    let attack = h
        .publish(
            1,
            EventPayload::RedAttack(Attack {
                kind: FaultKind::NetworkLatency,
                target: Service::Notifier,
                intensity: Some(600),
                justification: "Blue misses latency.".to_owned(),
                second: None,
            }),
        )
        .await;
    let in_progress = h.publish(1, phase(Phase::InProgress)).await;
    h.bus.flush().await.unwrap();

    // While the round is played: everything but Red's reasoning, live, in
    // the table, and for a client that comes back.
    let played = client.events(4).await;
    assert_eq!(played[0], opened);
    assert_eq!(played[1].payload, text(Side::Blue, "Nothing yet."));
    assert_eq!(played[2..], [attack.clone(), in_progress]);
    assert_eq!(seqs(&played), range(1, 4));
    assert_eq!(h.stored().await, played);
    let mut back = h.connect("?after=1", None).await;
    assert_eq!(back.events(3).await, played[1..]);

    let end = h.publish(1, phase(Phase::Finished)).await;
    let finished = h
        .publish(1, EventPayload::RoundFinished(round(1, Phase::Finished)))
        .await;

    let rest = client.events(4).await;
    assert_eq!(seqs(&rest), range(5, 8));
    assert_eq!(
        rest[0].payload,
        text(Side::Red, "I will slow the notifier down: ")
    );
    assert_eq!(rest[1].payload, text(Side::Red, "Blue misses latency."));
    assert!(rest[..2].iter().all(|event| event.round_id == round_id(1)));
    assert_eq!(rest[2..], [end, finished]);
    // Written before the attack, stored after it.
    assert!(rest[0].at < rest[1].at && rest[1].at < attack.at);
    // The client that came back gets them too, and a replay is the same.
    assert_eq!(back.events(4).await, rest);
    let everything: Vec<Event> = played.into_iter().chain(rest).collect();
    let mut replay = h.connect("?after=0", None).await;
    assert_eq!(replay.events(8).await, everything);
    assert_eq!(h.stored().await, everything);
    assert_eq!(
        everything.iter().filter(|event| is_red_text(event)).count(),
        2
    );
}

/// The acceptance criterion of the issue: a client that is cut off and comes
/// back with its position ends up with every event, in order.
async fn a_client_that_reconnects_with_its_position_gets_the_complete_sequence(h: &Harness) {
    let mut published = vec![
        h.publish(1, EventPayload::RoundOpened(round(1, Phase::Open)))
            .await,
    ];
    published.extend(h.publish_many(1, 9).await);

    // First connection: no position, six events read, then the cut.
    let mut received = Vec::new();
    let mut client = h.connect("", None).await;
    received.extend(client.events(6).await);
    drop(client);

    // The game goes on while the client is away.
    published.extend(h.publish_many(1, 15).await);

    // Second connection, the way the web client does it: `after`.
    let position = received.last().unwrap().seq;
    let mut client = h.connect(&format!("?after={position}"), None).await;
    received.extend(client.events(11).await);
    drop(client);
    published.extend(h.publish_many(1, 8).await);

    // Third connection, the way a browser does it by itself: the URL of the
    // first connection and the id of the last message.
    let position = received.last().unwrap().seq.to_string();
    let mut client = h.connect("", Some(&position)).await;
    published.extend(h.publish_many(1, 5).await);
    received.extend(client.events(published.len() - received.len()).await);

    assert_eq!(seqs(&received), range(1, 38));
    assert_eq!(received, published);
    assert_eq!(received, h.stored().await);
}

async fn open_streams_end_when_the_referee_shuts_down(h: &Harness) {
    h.publish_many(1, 7).await;
    let mut idle = h.connect("?after=7", None).await;
    let mut replaying = h.connect("?after=0", None).await;
    let mut unread = h.connect("", None).await;
    assert_eq!(replaying.events(2).await.len(), 2);

    // Fails when the server does not stop: an open stream would hold it.
    h.shut_down().await;

    // Each response ended cleanly, whatever it was doing.
    assert_eq!(idle.next_message().await, None);
    while replaying.next_message().await.is_some() {}
    while unread.next_message().await.is_some() {}
    // And nobody listens any more.
    let refused = h
        .http
        .get(format!("http://{}/api/live", h.addr))
        .send()
        .await;
    assert!(refused.is_err(), "{refused:?}");
}

/// Runs each scenario on the in-memory store and on PostgreSQL.
macro_rules! on_both_stores {
    ($($name:ident: $settings:expr;)*) => {
        mod memory {
            use super::*;

            $(
                #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                async fn $name() {
                    let harness = Harness::memory($settings).await;
                    super::$name(&harness).await;
                    harness.stop().await;
                }
            )*
        }

        mod postgres {
            use super::*;

            $(
                #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                async fn $name() {
                    let Some(harness) = Harness::postgres($settings).await else {
                        return;
                    };
                    super::$name(&harness).await;
                    harness.stop().await;
                }
            )*
        }
    };
}

on_both_stores! {
    answers_at_once_then_sends_each_event_as_one_message: small();
    every_kind_of_event_is_the_same_live_and_replayed: small();
    without_a_cursor_starts_at_the_opening_of_the_round_being_played: small();
    resumes_after_the_cursor_in_each_of_its_forms: small();
    a_cursor_ahead_of_the_newest_event_counts_as_none: small();
    a_cursor_that_is_not_a_sequence_number_is_refused: small();
    clients_that_connect_while_events_are_published_get_no_duplicate_and_no_hole: small();
    a_client_too_slow_for_the_channel_is_served_from_the_table: small();
    an_idle_stream_carries_heartbeats: fast_heartbeat();
    text_is_batched_and_comes_before_the_event_it_announced: small();
    numbered_chunks_are_streamed_once_each_in_batches: small();
    red_reasoning_comes_out_only_at_the_end_of_its_round: small();
    a_client_that_reconnects_with_its_position_gets_the_complete_sequence: small();
    open_streams_end_when_the_referee_shuts_down: small();
}

// --- what only the real database does ---------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_event_the_database_refuses_fails_its_publisher_and_leaves_no_hole() {
    let Some(h) = Harness::postgres(small()).await else {
        return;
    };
    let mut client = h.connect("?after=0", None).await;
    let first = h.publish(1, phase(Phase::Attack)).await;

    // Round 99 does not exist: the foreign key refuses the event.
    let refused = h
        .bus
        .publish(round_id(99), now(), phase(Phase::Attack))
        .await;
    let Err(PublishError::Store(error)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(error.constraint(), Some("events_round_id_fkey"));
    // So is its text, which is dropped without holding anything back.
    h.bus.text(round_id(99), Side::Blue, "lost").await.unwrap();
    assert!(h.bus.flush().await.is_err());

    let second = h.publish(1, phase(Phase::InProgress)).await;
    assert_eq!((first.seq, second.seq), (1, 2));
    assert_eq!(client.events(2).await, [first, second]);
    assert_eq!(h.bus.refills(), 0);

    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_its_database_the_referee_refuses_publishers_and_spectators() {
    let Some(h) = Harness::postgres(small()).await else {
        return;
    };
    h.publish(1, phase(Phase::Attack)).await;
    let mut client = h.connect("?after=0", None).await;
    assert_eq!(client.events(1).await.len(), 1);
    let Backend::Postgres(_, pool) = &h.backend else {
        unreachable!();
    };

    // The closest a test gets to an outage: no connection can be had.
    pool.close().await;

    let refused = h
        .bus
        .publish(round_id(1), now(), phase(Phase::InProgress))
        .await;
    assert!(
        matches!(refused, Err(PublishError::Store(_))),
        "{refused:?}"
    );
    let response = h.get("", None).await;
    assert_eq!(response.status(), 503);
    let body: serde_json::Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
    assert_eq!(
        body,
        json!({ "error": { "code": "unavailable", "message": "service unavailable" } })
    );
    // The stream that was open stays open: nothing was sent, nothing is lost.
    let quiet = timeout(Duration::from_millis(200), client.next_message()).await;
    assert!(quiet.is_err(), "{quiet:?}");

    h.stop().await;
}
