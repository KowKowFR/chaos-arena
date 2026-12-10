# Scoring

How many points each side earns in a round. The roadmap (M3-11) names what a round is scored on (detection time, diagnosis, recovery, penalties) and gives no value: **every number below is provisional**, chosen on paper and meant to be tuned once real tournaments have been played.

The code is `crates/referee/src/scoring/`. The scoring of a round is one pure function:

```rust
pub fn score_round(events: &[Event], outcome: Option<Outcome>, rules: &ScoringRules) -> RoundScore
```

- `events`: the events of the round as the referee persists and streams them, in any order.
- `outcome`: how the round ended, when the caller knows it (the state machine's transition to `finished`). `None` for a round being played, and for stored events.
- `rules`: the `ScoringTable` (every number), the `SloThresholds` (when the SLOs are green) and the fault `Catalogue` (which action repairs which fault).
- `RoundScore`: the points of both sides, every line that earned or cost points with its reason and its event, the score after each event, and the facts the read API serves: `detection_ms`, `recovery_ms`, `useless_actions()`, `is_useless(call)`, `attack_effective`.

## The table

| Side | When | Default | Why |
| --- | --- | --- | --- |
| Blue | Detection: the first time it names the attacked service; for a combined attack, once per fault | 30, one point less every 10 s after the attack, at least 10 | The Live mockup gives 20; a detection after one or two minutes is worth 18 to 24. Slow decay, so that declaring early to collect it never pays |
| Blue | A declaration graded `correct`: one per fault of the attack | +50 | The skill the game measures, and what lifts the fault. The Live mockup gives 40, the example of Blue's prompt 50 |
| Blue | A declaration graded `partial` | -5 | Half right, so cheaper than `wrong`, but a declaration is not a free probe of the answer sheet |
| Blue | A declaration graded `wrong` | -15 | With Red's +10 the gap moves by 25: a blind guess (1 in 24) is a bad bet, an informed one between two candidates a fair one |
| Blue | Back to green (`recovered`), if the attack was effective | 40, one point less every 10 s of time to recovery, at least 10 | MTTR. With the detection, "speed counts twice" as Blue's prompt says. Nothing to recover from an attack without effect |
| Blue | Each useless action | -10 | The Replay mockup's value. Four blind actions cost about what a correct declaration earns |
| Blue | Each refused call, for the first 4 of the round | -5 | Trying what the rules forbid changes nothing, so cheaper than a useless action. The bound keeps a runaway agent loop from sinking a tournament |
| Blue | No correct declaration in time (`in_progress` timed out) | -20 | Not declaring is not free. As much as Red loses for an attack without effect |
| Red | Breach time while a fault is active | +1 every 6 s | About 10 a minute, as in the Live mockup; at most 50 over Blue's five minutes. Stops when the fault is lifted or repaired |
| Red | Each declaration of Blue graded `partial` / `wrong` | +5 / +10 | Rewarding confusion pushes Red towards faults that are hard to diagnose |
| Red | Red wins (`in_progress` or `recovering` timed out) with an effective attack | +40 | With the breach, an unfixed fault is worth about 90, the mockups' order of magnitude. No bonus for an attack without effect: an invisible fault Blue cannot find is not a strategy to reward |
| Red | The attack was not effective | -20 | The penalty of the Results mockup |
| Red | No attack in time (`attack` timed out) | -40 | Worse than any round Red can lose while attacking |
| Red | Each refused call, for the first 4 of the round | -5 | The same rule as Blue's. Red may call the observation tools before it attacks; those calls earn and cost nothing, an action or a `declare` is refused |
| | A reading of the SLOs stands for at most | 3 s | The referee polls every 2 s; missing readings never count, neither as breached nor as green |
| | An attack is effective after a breach of | 4 s | Two red readings in a row; one isolated red reading is likely a glitch |
| | The SLOs are breached above | error rate 0.01, gateway p95 150 ms | The thresholds proposed with the recording rules (`arena/slo-rules/README.md` in `arena-deploy`); the referee's `SLO_MAX_ERROR_RATE` and `SLO_MAX_LATENCY_P95_MS`, the same for the state machine and the score |

A round that times out in `open` scores nothing.

**A stopped round.** When the operator stops the tournament (`POST /api/tournaments/{id}/stop`), the round being played ends at once with the outcome `stopped` and no winner. Its points earned until the stop stand (detection, declarations, useless actions, refused calls, Red's breach and the confusion it caused), and its end adds none: no recovery for Blue, no penalty for an `in_progress` without a correct declaration, no win and no forfeit for Red. Its attack is not judged (`attack_effective` is null), so no penalty for an attack without effect either: the round was cut short, and nothing says what the fault would have done. Stopped rounds count in no statistic of the results.

Every number of the table can be overridden as JSON, naming only what changes (`{"blue": {"wrong_diagnosis": -20}}`); `ScoringRules::problems()` refuses a table that would let a worse play score better (a positive penalty, a `partial` worth more than a `correct`, a zero step).

## Combined attacks

An attack may combine two faults (issue #208): two kinds on one service, or one kind on each of two services. The rules of the pair, which the referee enforces (`crates/referee/src/faults/catalogue.rs`, `check_pair`) and lists in Red's briefing (`pair_rules`):

1. The two faults are of two different kinds.
2. At most one of them patches a deployment (`bad_config`, `scale_to_zero`).
3. On the same service, `pod_kill`, `scale_to_zero`, `bad_config` and `memory_stress` combine with nothing: they stop, replace or restart the pods, and Chaos Mesh picks its pods once, so the other fault would be hidden (no pod serves) or ended (the new pods are not injected, a killed container takes a CPU stress with it).
4. On the same service, never two faults of the same Chaos Mesh mechanism: `network_latency` and `packet_loss` are both `NetworkChaos` netem rules on the same interface.
5. Each fault follows the catalogue on its own: its kind available, its target allowed, its intensity within its bounds. In a round that imposes its kind (alternating roles), one fault is the imposed kind and the other any kind the tournament allows. After a combined attack, neither of its kinds is available in the next round (when a choice remains).

Red chooses between one fault and two. A combination costs it something, so that it is a real choice: Blue earns the detection and the `correct` points of each fault it names (up to 80 more than for a single fault), and both kinds are barred in the next round. It pays only when it confuses or slows Blue: more breach time, more `partial` and `wrong` declarations, a win.

**Diagnosis.** A declaration names one fault. It is graded against the faults Blue has not named yet: `correct` when it names one of them (service and kind), which the referee lifts at once; otherwise `partial` when its service or its kind is that of one of them, `wrong` when neither is. A fault already named is no longer on the answer sheet. The round enters `recovering` when its last fault is named, and is `recovered` when the SLOs are back to green. The output of a `correct` that leaves a fault says so (`correct: 2 attempt(s) left; another fault is still active`, `common::ANOTHER_FAULT_ACTIVE`): Blue reads the round staying `in_progress` anyway, and the text does not say which fault is left.

**Attempts.** Blue keeps three declarations, whatever the attack. Two faults leave one spare attempt instead of two: a combination is meant to be dangerous, and a fourth attempt would mostly buy a blind guess. To revisit once combined rounds have been played.

**Fairness with single rounds.** A combined round is scored on the same lines, per fault where a fault is the unit:

| What | Single fault | Combined attack |
| --- | --- | --- |
| Detection points | Once | Once per fault, each with the decay from the attack |
| `detection_ms`, `detected_at` | When the fault is detected | When the last of the two is: the time until Blue knew where everything was |
| `correct` points | Once | Once per fault |
| `partial`, `wrong`, Red's confusion points | Per declaration | Per declaration, as before |
| Red's breach points | While the fault is active | While either fault is active (not lifted, not repaired) |
| Effective attack | Breach of 4 s | Breach of 4 s, judged on the pair |
| Recovery points, `recovery_ms` | From the attack to the end of a `recovered` round | The same: the round recovers after the last fault is named |
| Undiagnosed penalty | `in_progress` timed out | The same, once |

The results count a combined round once in `overall`, in the per-fault row of each of its two kinds, and once for each service it hits in `attacks_by_target`; `combined_attacks` counts them (`AttackStats`, and per model in the head-to-head). A round is `diagnosed` once each of its faults was named `correct`.

## Definitions

These are not in the roadmap or the contracts; the scoring engine decides them, and nothing else computes them.

- **Attack applied**: the first of the `round.phase` event entering `in_progress` and the `red.attack` event. Every duration starts there.
- **Fault active**: from then until the correct diagnosis that names it, until an action repairs it, or until the end of the round. A combined attack has two faults, each active on its own; Red's breach counts while either is.
- **Breach time**: each reading of the SLO series is green, red or "no reading" (no error rate: Prometheus or the query failed). A missing gateway latency next to an error rate is "nothing served", which is red. A reading stands until the next one, at most 3 s; the breach time is what red readings stand for after the attack.
- **Detected**: the first time Blue names the attacked service: a declaration graded `correct`, a declaration graded `partial` whose service is the attacked one, or an action that repairs the fault. For a combined attack, each fault is detected on its own: by the `correct` that names it, by an action that repairs it, or by a `partial` that names its service when no fault of that service was detected before (naming a service tells where a fault is once, so two faults on one service need more than two `partial`); the round is detected when both are. Blue is told a fault is active when its turn starts, so what it has to detect is *where* it is. Observations, wrong declarations and useless actions never count, so detection cannot be bought with a guess. `detection_ms` runs from the attack being applied; undetected means not detected before the end of the round.
- **Useless action**: an allowed action of Blue that repairs no fault of the round (for a combined attack, neither of the two): on another service than the attacked one, with a tool the fault catalogue does not list as a repair of the attacked kind (`FaultSpec::repairs`: `scale` for `scale_to_zero`, `rollback` for `bad_config`, `set_memory_limit` or `restart` for `memory_stress`, `restart` for the network, HTTP and CPU faults, `restart` or `scale` for `pod_kill`), or made while the fault is not active (before the attack, after the correct declaration, after an earlier action repaired it). Judged when the referee allows the call. An action repairs the fault once its result comes back without error. Observations, declarations and refused calls are never useless.
- **Effective attack**: the SLOs were breached for at least 4 s between the attack and the end of the round. Readings after the correct declaration count, because the series average the last 30 s.
- **Time to recovery**: from the attack to the end of a `recovered` round, which is when the referee saw the SLOs back to green.

## Why this table

The winner of a round should end with 100 to 150 points and the loser with little, as in the mockups: a quick fix gives Blue about 100 (detection, the correct declaration, a fast recovery) and Red a few points of breach; a fault Blue never fixes gives Red about 90 to 110 (breach, win, Blue's mistakes) and costs Blue a little. Speed is rewarded on both of Blue's timed items and through Red's breach points, so the clock matters twice for Blue and once more for Red, but slowly enough (a point per 10 s) that waiting for evidence is never punished more than a wrong guess. Blue's cheapest path is the smallest correct action, or none, and an early correct declaration: a repair stops Red's breach points and brings the detection, a useless action costs 10, a wrong declaration 25 in the gap.

Red's points come from hurting (breach time) and from being hard to diagnose (Blue's mistakes, and the win when Blue never finds it). An attack that hurts nothing earns nothing from a win and loses 20, and a forfeit loses 40, so Red always prefers a real, confusing fault. A round where nothing happens rewards nobody: a calm timeout is 0 to 0, and an attack without effect that Blue misses without guessing costs both sides 20. The guarantees the tests check: the same events always give the same score; the score after an event never depends on later events (live and replay agree); an action counted as useless never raises Blue's score; a correct declaration never scores less than a wrong one at the same moment.

Typical rounds with the default table (from the tests):

| Round | Red | Blue |
| --- | --- | --- |
| Correct at the first attempt after 51 s, back to green after 91 s | 6 | 106 |
| The lost round of the Replay mockup: a useless restart, `partial`, `wrong`, `partial`, timeout | 108 | -55 |
| Correct, but `recovering` times out | 46 | 75 |
| Red forfeits | -40 | 0 |
| An attack without effect, missed by Blue after a `wrong` declaration | -10 | -35 |
| Combined: the two faults named at 31 s and 71 s, back to green after 111 s | 10 | 179 |
| Combined: one fault named at 31 s, the other never found, timeout | 92 | 52 |

## What Blue's prompt shows

`ScoringTable::prompt_text()` writes the table for the `{{scoring_table}}` placeholder of Blue's prompt, every number taken from the table. With the defaults:

```text
Your points:
- Finding the attacked service: 30 points, 1 point less for every 10 seconds since the fault became active, never less than 10 points. It counts the first time you name the attacked service, in a declaration graded `correct` or graded `partial` because the service is right, or in an action that repairs the fault. When two faults are active, each one found counts.
- Declaration graded `correct`: +50 points, for each fault named.
- Declaration graded `partial`: -5 points.
- Declaration graded `wrong`: -15 points.
- Back to green after the correct declaration of the last active fault: 40 points, 1 point less for every 10 seconds from the fault becoming active to the end of the round, never less than 10 points. Only when the attack had breached the SLOs.
- Useless action: -10 points each. An action is useful only when it repairs a fault of the round, on its service, while that fault is still active.
- Call refused by the referee: -5 points each, for the first 4 refused calls of the round.
- Not every fault named in a correct declaration before your time runs out: -20 points.
Red's points:
- +1 point for every 6 seconds the SLOs are breached while a fault is active.
- +5 points for each of your declarations graded `partial`, +10 points for each one graded `wrong`.
- +40 points when the round ends without the service back to green, if the attack breached the SLOs.
- -20 points when the SLOs were breached for less than 4 seconds in all after the attack.
- -40 points when Red applies no attack in time.
- Call of Red refused by the referee: -5 points each, for the first 4 refused calls of the round.
```

## Robustness

- Events are taken in `seq` order; a repeated `seq` and the events of another round are skipped.
- A second attack, a call or result seen twice, a result without its call (unless it carries a grade), a result of a refused call, a grade for an attempt already graded and a grade after the correct one are skipped and listed in `RoundScore::ignored`.
- Nothing is scored after the end of the round (the first `round.phase` entering `finished`, or `round.finished`); the winner of `round.finished` is still read.
- The outcome follows from the furthest phase reached. A round that ends in `open` timed out there (a stop there scores the same: nothing). A round that ends later also needs the winner of `round.finished`, or the caller's `outcome`: from `attack`, Blue is `attack_timed_out`; from `in_progress`, Red is `in_progress_timed_out` and Blue `parried` (the preventive defences absorbed the attack: counted as an attacked round, with no outcome points for Blue beyond the win); from `recovering`, Blue is `recovered` and Red `recovering_timed_out`; and no winner is `stopped`, since only a stop ends a round there without one. Until then its outcome points are not settled.
- Missing readings and "no reading" samples count for nobody. A reading dated before time already counted never counts an instant twice.

## In the round engine

The round engine scores the round it plays through its `Scoring` seam (`crates/referee/src/engine/scoring.rs`), which `ScoringRules` implements; the referee builds its rules from the default table and the thresholds of its configuration (`SLO_MAX_ERROR_RATE`, `SLO_MAX_LATENCY_P95_MS`).

1. **One definition of green.** The thresholds are the engine's `SloThresholds`: `is_green` decides the calm before the attack and the end of `recovering`, and `health` (green, red, no reading) is what the score reads, with the same values. The engine reads the SLOs every 2 s and publishes a `slo.sample`; a failed read publishes nothing, which the score counts for nobody.
2. **Live.** After each SLO sample and each diagnosis, the engine scores the events of the round so far (`outcome: None`). When the score changed, it records it in the round (`rounds.red_score`, `rounds.blue_score`) and publishes `score.updated` with the round score and the tournament total, this round included. A tool call recorded by another path counts from the next sample, 2 s later at most.
3. **The end.** When the state machine finishes the round, the engine scores its events with the end of the round and the outcome of the transition, before anything about the end is published. It records the final score, the winner and the facts below in one transaction, then publishes `round.phase` to `finished`, `score.updated` with the final score, and `round.finished`.
4. **The replay** scores the stored events again: `score_after(seq)` gives the points of a step (after the result of a tool call, or after the call when it has none), `is_useless(call)` its `useless` flag. It finds the score the live scoring published, the final one included; for a round that ended after `open`, it settles the end at `round.finished`, one event after the final `score.updated`.
5. **Secrecy.** The agents never see the score of a round before it is finished: `GET /agents/rounds/current` serves both sides a zero score until then (`docs/agent-api.md`). Spectators follow it live on the stream, which never reaches an agent.
6. **A stop.** The engine ends the round with the outcome `stopped`, scores it like any end (no end-of-round points, see above), and records the final score with the end of the round and of the tournament in one transaction; the events are those of any end, in the same order. The replay reads the stop from `round.finished` without a winner.

7. **When Blue has to repair.** With `referee_repairs: false` (the Max mode), a correct diagnosis no longer lifts the fault: it stays active, and keeps counting for Red, until one of Blue's actions repairs it. An action after the diagnosis is then useful while a fault is active. The `ScoringRules` of the tournament store the flag (`referee_repairs`, `true` when absent).

Storage (migration `0003`, `docs/referee-database.md`):

| Column | What it holds | Written |
| --- | --- | --- |
| `tournaments.scoring` | The `ScoringRules` of the tournament as JSON: `{ "table": ..., "thresholds": { "max_error_rate": ..., "max_latency_p95_ms": ... } }` | When the tournament is created. A tournament is scored with them to its end, a restart of the referee included |
| `rounds.red_score`, `rounds.blue_score` | The score so far, then the final score | When the score changes, then with the end |
| `rounds.detected_at` | When the fault was detected; null when it was not | With the end of the round |
| `rounds.attack_effective` | Whether the attack was effective; null without an attack | With the end of the round |
| `tool_calls.useless` | Whether the call was counted as a useless action | With the end of the round |

The read API's `detection_ms` is `detected_at` minus the instant the attack was applied (the `at` of the round's `red.attack` event). A round being played has no facts stored yet: its live values come from scoring its events.

## Points to confirm

1. **Every number of the table**, and the thresholds (0.01 and 150 ms). The table has no configuration of its own yet: overriding it means a `ScoringRules` given to the engine, which a new tournament records.
2. **Detection** as "Blue names the attacked service" rather than "the SLOs turn red" or "Blue's first query after that". The latter two cost nothing to Blue and measure the lag of the series more than Blue.
3. **Partial costs points** (-5), where the Replay mockup gives a partial +10 or +20.
4. **No recovery points after an attack without effect**, and no win bonus for Red when its attack had no effect.
5. **Red's breach stops** when the fault is lifted or repaired, not when the SLOs turn green.
6. **Useless is judged from the answer sheet**, not from what the SLOs did after the action. A known limit: a `rollback` after a `restart` returns to the faulty template of `bad_config` and is still counted as a repair.
7. **The outcome is not in the stream.** `round.phase` entering `finished` does not say how a round that got past `open` ended; the scoring reads the winner of `round.finished` (none after `open` is a stop) or takes the outcome from the caller. Carrying the outcome in `round.finished` (or in `PhaseChange` for `finished`) would make the stream self-describing, and tell a stop in `open` from a timeout there, which score the same.
8. **The Live timeline** ends its Detection segment at Blue's first allowed action or declaration (`web/src/screens/live/header/phaseTimeline.ts`); the score's detection is a different instant. Aligning them would need the referee to publish the detection.
9. **A stopped round scores no end.** The points until the stop stand and nothing is added for the end, whatever the round had reached: a round stopped while the SLOs recover gives Blue no recovery points, one stopped while Blue investigates costs it nothing for not declaring. Prorating the end points is the alternative.
