//! The replay of `GET /api/rounds/{id}/log`.
//!
//! The steps are read from the events of the round, the record the live
//! stream was served from ([`steps`]):
//!
//! | Event | Step |
//! | --- | --- |
//! | `red.attack` | `attack`, Red's |
//! | `tool.call` | `tool_call` of the side of the call, completed by its `tool.result` |
//! | the first of `round.phase` to `finished` and `round.finished` | `finished`, the referee's |
//! | `agent.text` | the `reasoning` of the next step of its side |
//!
//! The reasoning of a step is found by instant, not by `seq`: the bus holds
//! Red's `agent.text` events until the end of their round and stores them
//! then, each dated when its text began. A step gets the text its side began
//! to write after its previous step, up to its own instant.
//!
//! The other events are not steps. Two of them make the markers of the log
//! ([`markers`]): the phases the round entered after it was opened
//! (`round.phase`), and the SLO samples at which the colour of the SLOs
//! changed, judged with the thresholds of the tournament (`slo.sample`). The
//! usage of the model calls (`llm.usage`) gives each step of a side its
//! `model_ms` ([`model_times`]).
//!
//! The score of a step is the score of the round right after it: the
//! scoring of the round's events with the rules of its tournament, after
//! the event of the step, or after the result of a tool call
//! ([`RoundScore::score_after`]); the final score for the `finished` step.
//! A tool call is `useless` when the scoring counted it so: stored with the
//! end of a finished round, scored live for a round being played.
//!
//! # Secrecy
//!
//! The log is served while its round is played, through
//! [`RoundLog::redacted`]: Blue's steps only, no analysis, and the summary
//! without the answer sheet.

use std::collections::{BTreeSet, HashMap};

use common::read_api::{
    Actor, MarkerDetail, RoundLog, RoundMarker, RoundOutcome, RoundStep, SloColour, StepDetail,
};
use common::{Event, EventPayload, Phase, Round, RoundId, Score, Side, Timestamp, ToolCallId};
use sqlx::PgPool;

use super::rounds::{self, RoundRecord};
use super::{snapshot, stored_records, ReadError};
use crate::db::read_api::RoundScope;
use crate::db::{events, tool_calls, tournaments, DbError};
use crate::engine::{SloHealth, SloThresholds};
use crate::scoring::RoundScore;

/// The steps of `round` from its events, in the order they happened.
///
/// `score_after(seq)` is the score of the round right after the event
/// `seq`, and `is_useless(call)` whether the scoring counted the call as a
/// useless action. `outcome` is how the round ended, `None` while it is
/// played: a round being played has no `finished` step. Events of another
/// round, a second attack, a call or a result seen twice and a result
/// without its call are skipped. A finished round whose end has no event
/// still gets its `finished` step, at its end. The reasoning of each step is
/// the text of [`reasoning`].
#[must_use]
pub fn steps(
    round: &Round,
    outcome: Option<RoundOutcome>,
    events: &[Event],
    score_after: impl Fn(u64) -> Score,
    is_useless: impl Fn(ToolCallId) -> bool,
) -> Vec<RoundStep> {
    let mut events: Vec<&Event> = events
        .iter()
        .filter(|event| event.round_id == round.id)
        .collect();
    events.sort_by_key(|event| event.seq);

    let offset = |event_at: Timestamp| {
        u64::try_from((event_at - round.opened_at).num_milliseconds()).unwrap_or(0)
    };
    let mut steps: Vec<RoundStep> = Vec::new();
    let mut calls: HashMap<ToolCallId, usize> = HashMap::new();
    let mut attacked = false;
    let mut ended = false;

    for event in &events {
        let at = event.at;
        match &event.payload {
            EventPayload::RedAttack(attack) if !attacked && !ended => {
                attacked = true;
                steps.push(RoundStep::new(
                    at,
                    offset(at),
                    "",
                    score_after(event.seq),
                    StepDetail::Attack {
                        attack: attack.clone(),
                    },
                ));
            }
            EventPayload::ToolCall(call) if !ended && !calls.contains_key(&call.id) => {
                calls.insert(call.id, steps.len());
                steps.push(RoundStep::new(
                    at,
                    offset(at),
                    "",
                    score_after(event.seq),
                    StepDetail::ToolCall {
                        call: call.clone(),
                        result: None,
                        useless: call.verdict.is_allowed() && is_useless(call.id),
                    },
                ));
            }
            EventPayload::ToolResult(result) => {
                let Some(step) = calls
                    .get(&result.call_id)
                    .and_then(|&index| steps.get_mut(index))
                else {
                    continue;
                };
                if let StepDetail::ToolCall {
                    result: slot @ None,
                    ..
                } = &mut step.detail
                {
                    *slot = Some(result.clone());
                    step.score = score_after(event.seq);
                }
            }
            EventPayload::RoundPhase(change) if change.phase == Phase::Finished && !ended => {
                ended = push_end(&mut steps, round, outcome, at, offset(at));
            }
            EventPayload::RoundFinished(_) if !ended => {
                ended = push_end(&mut steps, round, outcome, at, offset(at));
            }
            _ => {}
        }
    }

    if !ended {
        if let Some(end) = round.finished_at {
            push_end(&mut steps, round, outcome, end, offset(end));
        }
    }
    reasoning(&mut steps, &events);
    model_times(&mut steps, &events);
    steps
}

/// Gives each step of a side the time its model worked since the side's
/// previous step: the sum of the `duration_ms` of the `llm.usage` events of
/// the side reported after its previous step, up to the instant of the step.
/// A side that reported no model call in the round keeps `None`, and so does
/// the referee.
fn model_times(steps: &mut [RoundStep], events: &[&Event]) {
    let mut usage: HashMap<Side, Vec<(Timestamp, u64)>> = HashMap::new();
    for event in events {
        if let EventPayload::LlmUsage(call) = &event.payload {
            usage
                .entry(call.side)
                .or_default()
                .push((event.at, call.duration_ms));
        }
    }

    let mut previous: HashMap<Side, Timestamp> = HashMap::new();
    for step in steps {
        let side = match step.actor {
            Actor::Red => Side::Red,
            Actor::Blue => Side::Blue,
            Actor::Referee => continue,
        };
        let Some(calls) = usage.get(&side) else {
            continue;
        };
        let since = previous.get(&side).copied();
        let total = calls
            .iter()
            .filter(|&&(at, _)| since.is_none_or(|since| at > since) && at <= step.at)
            .map(|&(_, ms)| ms)
            .fold(0u64, u64::saturating_add);
        step.model_ms = Some(total);
        previous.insert(side, step.at);
    }
}

/// The markers of `round` from its events, in the order they happened: each
/// phase it entered after it was opened, and each SLO sample at which the
/// SLOs changed colour, judged with `thresholds`. The colour before the
/// first sample is the colour of that sample, so the first marker of the
/// SLOs is a change, never the opening colour. A sample that is no reading
/// changes nothing.
#[must_use]
pub fn markers(round: &Round, events: &[Event], thresholds: &SloThresholds) -> Vec<RoundMarker> {
    let mut events: Vec<&Event> = events
        .iter()
        .filter(|event| event.round_id == round.id)
        .collect();
    events.sort_by_key(|event| event.seq);

    let offset = |event_at: Timestamp| {
        u64::try_from((event_at - round.opened_at).num_milliseconds()).unwrap_or(0)
    };
    let mut markers = Vec::new();
    let mut colour: Option<SloColour> = None;
    let mut phases: BTreeSet<Phase> = BTreeSet::new();

    for event in events {
        let detail = match &event.payload {
            EventPayload::RoundPhase(change)
                if change.phase != Phase::Open && phases.insert(change.phase) =>
            {
                MarkerDetail::Phase {
                    phase: change.phase,
                }
            }
            EventPayload::SloSample(sample) => {
                let now = match thresholds.health(sample) {
                    SloHealth::Green => SloColour::Green,
                    SloHealth::Red => SloColour::Red,
                    SloHealth::NoReading => continue,
                };
                let before = colour.replace(now);
                if before.is_none_or(|before| before == now) {
                    continue;
                }
                MarkerDetail::Slo {
                    colour: now,
                    gateway_error_rate_permille: sample
                        .gateway_error_rate
                        .and_then(|rate| rounded(rate * 1000.0))
                        .and_then(|permille| u32::try_from(permille).ok()),
                    gateway_latency_p95_ms: sample.gateway_latency_p95_ms.and_then(rounded),
                }
            }
            _ => continue,
        };
        markers.push(RoundMarker {
            at: event.at,
            offset_ms: offset(event.at),
            detail,
        });
    }
    markers
}

/// A measure rounded to a whole number; `None` when it is not a finite,
/// non-negative number.
fn rounded(value: f64) -> Option<u64> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    // A measure of the SLOs is far below `u64::MAX`: the cast cannot wrap.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(value.round() as u64)
}

/// Gives each step of a side the text its side began to write after the
/// side's previous step, up to the instant of the step, in one piece. A
/// text is found by the instant it began, then by `seq`: Red's are stored at
/// the end of the round. Text written after the last step of its side
/// belongs to no step, and the referee writes none.
fn reasoning(steps: &mut [RoundStep], events: &[&Event]) {
    let mut written: HashMap<Side, Vec<(Timestamp, u64, &str)>> = HashMap::new();
    for event in events {
        if let EventPayload::AgentText(text) = &event.payload {
            written
                .entry(text.side)
                .or_default()
                .push((event.at, event.seq, text.text.as_str()));
        }
    }
    for texts in written.values_mut() {
        texts.sort_by_key(|&(at, seq, _)| (at, seq));
    }

    // Where the text of each side not given to a step yet starts.
    let mut given: HashMap<Side, usize> = HashMap::new();
    for step in steps {
        let side = match step.actor {
            Actor::Red => Side::Red,
            Actor::Blue => Side::Blue,
            Actor::Referee => continue,
        };
        let Some(texts) = written.get(&side) else {
            continue;
        };
        let start = given.get(&side).copied().unwrap_or(0);
        let before = texts
            .get(start..)
            .unwrap_or_default()
            .iter()
            .take_while(|&&(at, _, _)| at <= step.at)
            .count();
        step.reasoning = texts
            .get(start..start + before)
            .unwrap_or_default()
            .iter()
            .map(|&(_, _, text)| text)
            .collect();
        given.insert(side, start + before);
    }
}

/// Adds the `finished` step of a round that ended with `outcome`, with its
/// final score; nothing while the round is played. Whether the end is
/// written.
fn push_end(
    steps: &mut Vec<RoundStep>,
    round: &Round,
    outcome: Option<RoundOutcome>,
    at: Timestamp,
    offset_ms: u64,
) -> bool {
    let Some(outcome) = outcome else {
        return false;
    };
    steps.push(RoundStep::new(
        at,
        offset_ms,
        "",
        round.score,
        StepDetail::Finished { outcome },
    ));
    true
}

/// Reads the round `id` and its events in one snapshot, and computes its
/// log.
///
/// # Errors
///
/// [`ReadError::RoundNotFound`] when `id` names nothing, [`ReadError::Db`]
/// when the record cannot be read.
pub async fn log(db: &PgPool, id: RoundId) -> Result<RoundLog, ReadError> {
    let mut tx = snapshot(db).await?;

    let (records, _) = stored_records(&mut tx, RoundScope::Round(id)).await?;
    let mut record = records
        .into_iter()
        .next()
        .ok_or(ReadError::RoundNotFound(id))?;
    let tournament_id = record.round.tournament_id;
    let tournament = tournaments::find(&mut *tx, tournament_id)
        .await?
        .ok_or(ReadError::TournamentNotFound(tournament_id))?;
    let rules = tournaments::find_scoring(&mut *tx, tournament_id).await?;
    let thresholds = rules
        .as_ref()
        .map_or_else(SloThresholds::default, |rules| rules.thresholds);
    let events = events::list_for_round(&mut *tx, id).await?;
    let scored = rounds::score(&events, rules.as_ref());

    let finished = record.round.phase == Phase::Finished;
    let useless: BTreeSet<ToolCallId> = if finished {
        tool_calls::useless_of_round(&mut *tx, id)
            .await?
            .into_iter()
            .collect()
    } else {
        record.scoring = rounds::live_facts(scored.as_ref());
        scored
            .as_ref()
            .map(|scored| scored.useless_calls.iter().copied().collect())
            .unwrap_or_default()
    };
    tx.commit().await.map_err(DbError::from)?;

    Ok(round_log(
        &record,
        tournament.config.max_round_duration_ms,
        &events,
        scored.as_ref(),
        &useless,
        &thresholds,
    ))
}

/// The log of the round of `record` from its events, redacted.
#[must_use]
pub fn round_log(
    record: &RoundRecord,
    max_round_duration_ms: u64,
    events: &[Event],
    scored: Option<&RoundScore>,
    useless: &BTreeSet<ToolCallId>,
    thresholds: &SloThresholds,
) -> RoundLog {
    let steps = steps(
        &record.round,
        record.outcome(),
        events,
        |seq| scored.map_or_else(Score::default, |scored| scored.score_after(seq)),
        |call| useless.contains(&call),
    );

    RoundLog {
        summary: record.summary(),
        max_round_duration_ms,
        steps,
        markers: markers(&record.round, events, thresholds),
        analysis: None,
    }
    .redacted()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;

    use common::read_api::{Actor, RoundLog, RoundOutcome, StepDetail};
    use common::{
        AgentText, DiagnosisOutcome, Event, EventPayload, GradedDiagnosis, Phase, PhaseChange,
        RefusalReason, Round, RoundId, Score, ScoreUpdate, Side, ToolCall, ToolCallId, ToolName,
        ToolResult, ToolVerdict,
    };
    use serde_json::json;
    use sqlx::types::Uuid;

    use super::{markers, round_log, steps};
    use crate::engine::SloThresholds;
    use crate::read_api::rounds::tests::{at, attack, attacked, graded, round};
    use crate::read_api::rounds::RoundRecord;

    /// Red's secret, in its reasoning.
    const RED_THOUGHT: &str = "Blue often blames the wrong service.";

    fn call_id(n: u128) -> ToolCallId {
        ToolCallId(Uuid::from_u128(n))
    }

    fn call(n: u128, side: Side, tool: ToolName, verdict: ToolVerdict) -> ToolCall {
        ToolCall {
            id: call_id(n),
            side,
            tool,
            args: json!({ "service": "tasks" }).as_object().cloned().unwrap(),
            verdict,
        }
    }

    fn result(n: u128, diagnosis: Option<GradedDiagnosis>) -> ToolResult {
        ToolResult {
            call_id: call_id(n),
            output: "ok".to_owned(),
            is_error: false,
            diagnosis,
        }
    }

    fn text(side: Side, text: &str) -> EventPayload {
        EventPayload::AgentText(AgentText {
            side,
            text: text.to_owned(),
        })
    }

    fn phase(phase: Phase) -> EventPayload {
        EventPayload::RoundPhase(PhaseChange { phase })
    }

    /// The events of `round`, numbered from 1, at the given seconds after
    /// 14:45.
    fn events(round: RoundId, payloads: Vec<(i64, EventPayload)>) -> Vec<Event> {
        payloads
            .into_iter()
            .zip(1..)
            .map(|((seconds, payload), seq)| Event {
                seq,
                at: at("2026-12-07T14:45:00Z") + chrono::TimeDelta::seconds(seconds),
                round_id: round,
                payload,
            })
            .collect()
    }

    /// A round of the Replay mockup: Red attacks, Blue looks, restarts the
    /// wrong service, tries a refused scale, declares a `partial` diagnosis,
    /// and the round times out. As the bus stores them, Red's reasoning comes
    /// right before the end, dated when it was written.
    fn lost_round(finished: &Round) -> Vec<Event> {
        let mut opened = finished.clone();
        opened.phase = Phase::Open;
        let partial = graded(1, DiagnosisOutcome::Partial);
        events(
            finished.id,
            vec![
                (0, EventPayload::RoundOpened(opened)),
                (10, phase(Phase::Attack)),
                (14, EventPayload::RedAttack(attack())),
                (14, phase(Phase::InProgress)),
                (20, text(Side::Blue, "Which service ")),
                (21, text(Side::Blue, "is slow?")),
                (
                    25,
                    EventPayload::ToolCall(call(
                        1,
                        Side::Blue,
                        ToolName::Pods,
                        ToolVerdict::Allowed,
                    )),
                ),
                (26, EventPayload::ToolResult(result(1, None))),
                (30, text(Side::Blue, "I restart tasks.")),
                (
                    31,
                    EventPayload::ToolCall(call(
                        2,
                        Side::Blue,
                        ToolName::Restart,
                        ToolVerdict::Allowed,
                    )),
                ),
                (
                    33,
                    EventPayload::ScoreUpdated(ScoreUpdate {
                        round: Score { red: 3, blue: -10 },
                        tournament: Score::default(),
                    }),
                ),
                (35, EventPayload::ToolResult(result(2, None))),
                (
                    40,
                    EventPayload::ToolCall(call(
                        3,
                        Side::Blue,
                        ToolName::Scale,
                        ToolVerdict::Refused {
                            reason: RefusalReason::OutOfBounds,
                            message: "replicas must be between 1 and 5".to_owned(),
                        },
                    )),
                ),
                (
                    50,
                    EventPayload::ToolCall(call(
                        4,
                        Side::Blue,
                        ToolName::Declare,
                        ToolVerdict::Allowed,
                    )),
                ),
                (51, EventPayload::ToolResult(result(4, Some(partial)))),
                (12, text(Side::Red, RED_THOUGHT)),
                (600, phase(Phase::Finished)),
                (600, EventPayload::RoundFinished(finished.clone())),
            ],
        )
    }

    /// The score after event `seq`: Red has as many points as the `seq`.
    fn by_seq(seq: u64) -> Score {
        Score {
            red: i32::try_from(seq).unwrap(),
            blue: 0,
        }
    }

    /// The log of the lost round of the Replay mockup once finished, and
    /// while it was played.
    pub(crate) fn logs() -> [RoundLog; 2] {
        let finished = lost();
        let mut running = lost();
        running.round = round(1, Phase::InProgress, None);
        let useless = BTreeSet::from([call_id(2)]);

        [
            round_log(
                &finished,
                600_000,
                &lost_round(&finished.round),
                None,
                &useless,
                &SloThresholds::default(),
            ),
            round_log(
                &running,
                600_000,
                &lost_round(&running.round),
                None,
                &useless,
                &SloThresholds::default(),
            ),
        ]
    }

    fn lost() -> RoundRecord {
        let mut record = attacked(Side::Red, vec![graded(1, DiagnosisOutcome::Partial)]);
        record.round.score = Score { red: 99, blue: -25 };
        record
    }

    #[test]
    fn the_steps_of_a_finished_round_follow_its_events() {
        let record = lost();
        let events = lost_round(&record.round);
        let useless = |call: ToolCallId| call == call_id(2) || call == call_id(3);

        let steps = steps(&record.round, record.outcome(), &events, by_seq, useless);

        let actors: Vec<Actor> = steps.iter().map(|step| step.actor).collect();
        assert_eq!(
            actors,
            [
                Actor::Red,
                Actor::Blue,
                Actor::Blue,
                Actor::Blue,
                Actor::Blue,
                Actor::Referee
            ]
        );
        let offsets: Vec<u64> = steps.iter().map(|step| step.offset_ms).collect();
        assert_eq!(offsets, [14_000, 25_000, 31_000, 40_000, 50_000, 600_000]);

        // Each side's text goes to its own next step.
        assert_eq!(steps[0].reasoning, RED_THOUGHT);
        assert_eq!(steps[1].reasoning, "Which service is slow?");
        assert_eq!(steps[2].reasoning, "I restart tasks.");
        assert_eq!(steps[3].reasoning, "");
        assert_eq!(steps[5].reasoning, "");

        // The score right after the step: after the result of a call, after
        // the call when it has none, the final score at the end.
        let scores: Vec<i32> = steps.iter().map(|step| step.score.red).collect();
        assert_eq!(scores, [3, 8, 12, 13, 15, 99]);

        let StepDetail::ToolCall {
            result, useless, ..
        } = &steps[2].detail
        else {
            panic!("{:?}", steps[2]);
        };
        assert!(*useless);
        assert_eq!(result.as_ref().unwrap().call_id, call_id(2));
        // A refused call is never useless, whatever the scoring says.
        assert!(matches!(
            steps[3].detail,
            StepDetail::ToolCall {
                result: None,
                useless: false,
                ..
            }
        ));
        let StepDetail::ToolCall { result, .. } = &steps[4].detail else {
            panic!("{:?}", steps[4]);
        };
        assert_eq!(
            result.as_ref().unwrap().diagnosis.unwrap().outcome,
            DiagnosisOutcome::Partial
        );
        assert_eq!(
            steps[5].detail,
            StepDetail::Finished {
                outcome: RoundOutcome::InProgressTimedOut
            }
        );
        assert!(steps.iter().all(|step| step.actor == step.detail.actor()));
    }

    #[test]
    fn a_step_gets_the_text_its_side_began_before_it() {
        let record = lost();
        let mut events = lost_round(&record.round);
        let last = events.last().unwrap().clone();
        let mut push = |seconds: i64, side: Side, written: &str| {
            events.push(Event {
                seq: last.seq + 1 + u64::try_from(events.len()).unwrap(),
                at: at("2026-12-07T14:45:00Z") + chrono::TimeDelta::seconds(seconds),
                round_id: record.round.id,
                payload: text(side, written),
            });
        };
        // Written at the instant of the scale, and after the last step.
        push(40, Side::Blue, "Scale it up.");
        push(700, Side::Blue, "Too late.");
        push(800, Side::Red, "Too late too.");

        let steps = steps(&record.round, record.outcome(), &events, by_seq, |_| false);

        let reasoning: Vec<&str> = steps.iter().map(|step| step.reasoning.as_str()).collect();
        assert_eq!(
            reasoning,
            [
                RED_THOUGHT,
                "Which service is slow?",
                "I restart tasks.",
                "Scale it up.",
                "",
                ""
            ]
        );
    }

    #[test]
    fn repeated_foreign_and_orphan_events_make_no_step() {
        let record = lost();
        let mut events = lost_round(&record.round);
        let other_round = RoundId(Uuid::from_u128(77));
        let repeated: Vec<Event> = events
            .iter()
            .filter(|event| {
                matches!(
                    event.payload,
                    EventPayload::RedAttack(_) | EventPayload::ToolCall(_)
                )
            })
            .cloned()
            .map(|mut event| {
                event.seq += 100;
                event
            })
            .collect();
        events.extend(repeated);
        events.push(Event {
            seq: 500,
            at: at("2026-12-07T14:50:00Z"),
            round_id: other_round,
            payload: EventPayload::RedAttack(attack()),
        });
        events.push(Event {
            seq: 501,
            at: at("2026-12-07T14:50:00Z"),
            round_id: record.round.id,
            payload: EventPayload::ToolResult(result(42, None)),
        });
        events.push(Event {
            seq: 502,
            at: at("2026-12-07T14:56:00Z"),
            round_id: record.round.id,
            payload: text(Side::Blue, "after the end"),
        });

        let steps = steps(&record.round, record.outcome(), &events, by_seq, |_| false);

        assert_eq!(steps.len(), 6);
        assert_eq!(steps[5].detail.actor(), Actor::Referee);
    }

    #[test]
    fn a_finished_round_without_its_end_events_still_ends() {
        let record = lost();
        let events: Vec<Event> = lost_round(&record.round)
            .into_iter()
            .filter(|event| {
                !matches!(
                    event.payload,
                    EventPayload::RoundFinished(_) | EventPayload::RoundPhase(_)
                )
            })
            .collect();

        let steps = steps(&record.round, record.outcome(), &events, by_seq, |_| false);

        let end = steps.last().unwrap();
        assert_eq!(end.at, record.round.finished_at.unwrap());
        assert_eq!(end.offset_ms, 600_000);
        assert_eq!(end.score, record.round.score);
    }

    #[test]
    fn the_log_of_a_round_being_played_holds_blue_s_steps_only() {
        let mut record = lost();
        record.round = round(1, Phase::InProgress, None);
        // While the round is played the record holds none of Red's
        // reasoning.
        let events: Vec<Event> = lost_round(&record.round)
            .into_iter()
            .filter(|event| event.seq < 16)
            .collect();
        let useless = BTreeSet::from([call_id(2)]);

        let log = round_log(
            &record,
            600_000,
            &events,
            None,
            &useless,
            &SloThresholds::default(),
        );

        assert!(log.keeps_the_secret());
        assert_eq!(log.max_round_duration_ms, 600_000);
        assert_eq!(log.analysis, None);
        assert_eq!(log.summary.attack, None);
        assert_eq!(log.steps.len(), 4);
        assert!(log.steps.iter().all(|step| step.actor == Actor::Blue));
        // Live values: the useless restart is flagged, the score is the
        // one without a scoring.
        assert!(matches!(
            log.steps[1].detail,
            StepDetail::ToolCall { useless: true, .. }
        ));
        assert!(log.steps.iter().all(|step| step.score == Score::default()));
        let json = serde_json::to_string(&log).unwrap();
        assert!(!json.contains(RED_THOUGHT), "{json}");
        assert!(!json.contains("\"type\":\"attack\""), "{json}");
    }

    #[test]
    fn the_log_of_a_finished_round_keeps_everything() {
        let record = lost();
        let events = lost_round(&record.round);

        let log = round_log(
            &record,
            600_000,
            &events,
            None,
            &BTreeSet::new(),
            &SloThresholds::default(),
        );

        assert_eq!(log.steps.len(), 6);
        assert_eq!(log.steps[0].actor, Actor::Red);
        assert_eq!(log.summary.attack, Some(attack()));
        assert_eq!(log.steps.last().unwrap().score, record.round.score);
    }

    #[test]
    fn the_steps_are_dated_on_the_round_clock() {
        let record = lost();
        let events = lost_round(&record.round);

        let steps = steps(&record.round, record.outcome(), &events, by_seq, |_| false);

        for step in &steps {
            let elapsed = step.at - record.round.opened_at;
            assert_eq!(
                i64::try_from(step.offset_ms).unwrap(),
                elapsed.num_milliseconds()
            );
        }
        assert!(steps.windows(2).all(|pair| pair[0].at <= pair[1].at));
        assert_eq!(steps[0].detail, StepDetail::Attack { attack: attack() });
    }

    fn slo(error_rate: Option<f64>, latency_ms: Option<f64>) -> EventPayload {
        EventPayload::SloSample(common::SloSample {
            gateway_error_rate: error_rate,
            gateway_latency_p95_ms: latency_ms,
            service_latency_p95_ms: std::collections::BTreeMap::new(),
        })
    }

    fn usage(round: RoundId, side: Side, duration_ms: u64) -> EventPayload {
        EventPayload::LlmUsage(common::LlmUsage {
            round_id: round,
            side,
            model: "claude-haiku-5-5".to_owned(),
            input_tokens: 1,
            output_tokens: 1,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
            duration_ms,
            cost_micro_usd: 1,
        })
    }

    #[test]
    fn markers_are_the_phases_entered_and_the_changes_of_colour() {
        let finished = round(1, Phase::Finished, None);
        let events = events(
            finished.id,
            vec![
                (0, phase(Phase::Open)),
                (1, slo(Some(0.0), Some(70.0))),
                (10, phase(Phase::Attack)),
                (14, phase(Phase::InProgress)),
                (16, slo(Some(0.0), Some(80.0))),
                (18, slo(Some(0.0985), Some(2_245.6))),
                (20, slo(None, None)),
                (22, slo(Some(0.2), Some(2_400.0))),
                (30, phase(Phase::Recovering)),
                (40, slo(Some(0.0), Some(69.4))),
                (52, phase(Phase::Finished)),
                (52, phase(Phase::Finished)),
            ],
        );

        let markers = markers(&finished, &events, &SloThresholds::default());
        let json = serde_json::to_value(&markers).unwrap();

        assert_eq!(
            json,
            json!([
                { "at": "2026-12-07T14:45:10Z", "offset_ms": 10_000, "type": "phase", "phase": "attack" },
                { "at": "2026-12-07T14:45:14Z", "offset_ms": 14_000, "type": "phase", "phase": "in_progress" },
                {
                    "at": "2026-12-07T14:45:18Z", "offset_ms": 18_000, "type": "slo", "colour": "red",
                    "gateway_error_rate_permille": 99, "gateway_latency_p95_ms": 2_246
                },
                { "at": "2026-12-07T14:45:30Z", "offset_ms": 30_000, "type": "phase", "phase": "recovering" },
                {
                    "at": "2026-12-07T14:45:40Z", "offset_ms": 40_000, "type": "slo", "colour": "green",
                    "gateway_error_rate_permille": 0, "gateway_latency_p95_ms": 69
                },
                { "at": "2026-12-07T14:45:52Z", "offset_ms": 52_000, "type": "phase", "phase": "finished" },
            ])
        );
    }

    #[test]
    fn a_step_gets_the_model_time_of_its_side_since_its_previous_step() {
        let finished = round(1, Phase::Finished, None);
        let id = finished.id;
        let events = events(
            id,
            vec![
                (10, phase(Phase::Attack)),
                (12, usage(id, Side::Red, 3_000)),
                (13, usage(id, Side::Red, 2_000)),
                (14, EventPayload::RedAttack(attack())),
                (14, phase(Phase::InProgress)),
                (16, usage(id, Side::Blue, 1_500)),
                (
                    17,
                    EventPayload::ToolCall(call(
                        1,
                        Side::Blue,
                        ToolName::Pods,
                        ToolVerdict::Allowed,
                    )),
                ),
                (
                    17,
                    EventPayload::ToolCall(call(
                        2,
                        Side::Blue,
                        ToolName::Logs,
                        ToolVerdict::Allowed,
                    )),
                ),
                (20, usage(id, Side::Blue, 2_500)),
                (
                    21,
                    EventPayload::ToolCall(call(
                        3,
                        Side::Blue,
                        ToolName::Declare,
                        ToolVerdict::Allowed,
                    )),
                ),
                (25, usage(id, Side::Blue, 900)),
                (40, phase(Phase::Finished)),
            ],
        );

        let steps = steps(
            &finished,
            Some(RoundOutcome::Recovered),
            &events,
            |_| Score::default(),
            |_| false,
        );
        let times: Vec<(Actor, Option<u64>)> = steps
            .iter()
            .map(|step| (step.actor, step.model_ms))
            .collect();

        assert_eq!(
            times,
            [
                (Actor::Red, Some(5_000)),
                (Actor::Blue, Some(1_500)),
                (Actor::Blue, Some(0)),
                (Actor::Blue, Some(2_500)),
                (Actor::Referee, None),
            ]
        );
    }

    #[test]
    fn a_side_without_model_calls_has_no_model_time() {
        let finished = round(1, Phase::Finished, None);
        let steps = steps(
            &finished,
            Some(RoundOutcome::Recovered),
            &lost_round(&finished),
            |_| Score::default(),
            |_| false,
        );
        assert!(steps.iter().all(|step| step.model_ms.is_none()));
    }
}
