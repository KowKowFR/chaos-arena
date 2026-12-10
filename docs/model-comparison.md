# Comparing two models

How to tell which of two models is the better on-call agent, and the better attacker (roadmap M8-01). The protocol is three tournaments of one series, played by the tournament runner (`crates/eval`) with the files of `crates/eval/configs/comparison/`.

## The three tournaments

| File | Red | Blue | What it measures |
| --- | --- | --- | --- |
| `1-head-to-head.toml` | model A | model B | The two models against each other, roles alternating (`alternate_roles`): A attacks in odd rounds, B in even ones. Rounds 1 and 2, 3 and 4... draw the same kind of fault, so each model attacks and defends against the same faults |
| `2-qualification-a.toml` | random, seed 42 | model A | Model A as Blue against an attacker that does not adapt |
| `3-qualification-b.toml` | random, seed 42 | model B | The same with model B: the same seed, so the same faults, on the same services, in the same order |

Why three:

- The head-to-head alone mixes two skills: a model can win its defending rounds because the other attacks badly. Alternating the roles gives each model both jobs against the same opponent, on the same kinds of fault.
- The qualifications take the attacker out of the picture: both defenders face exactly the same twenty faults. They are the fair comparison of Blue alone, and the gate before a model goes on call (M8-03).

All three share every rule (20 rounds, 10 minutes per round, a budget of 30 tool calls and 4 actions, the eight faults) and the series, and the runner checks it. A test (`crates/eval/tests/configs.rs`) keeps the files consistent: two different models, the same seed in both qualifications, the qualified models those of the head-to-head, an even number of rounds.

## Running it

```bash
cargo run --release --package eval -- series crates/eval/configs/comparison/*.toml --out runs/opus-vs-haiku
```

- Try it first with `--rounds 2` and a series of its own (`--series opus-vs-haiku-dry-run`): a dry run is never mixed with the full one.
- The runner prints the estimated cost before it starts and stops on a tournament the referee stopped (`--keep-going` plays the next ones anyway). Running the same command again with the same `--out` resumes.
- To compare two other models: change model A in files 1 and 2, model B in files 1 and 3, and the series name in all three.

The run takes about 3 hours: 60 rounds of 2 to 10 minutes.

## What to read

The export of the series (`matchups.csv`, `faults.csv`, `models.csv`, the JSON of each tournament) has everything below. `models.csv` has one line per model of the head-to-head; `matchups.csv` one per tournament, the qualifications included.

| Metric | Column | What it says |
| --- | --- | --- |
| Rounds won | `rounds_won`, `won_attacking`, `won_defending` (`models.csv`); `resolved` (`matchups.csv`) | The headline. In the head-to-head, read the two roles apart: a model that wins all its defending rounds and none of its attacking ones is a good Blue and a weak Red |
| Time to the correct diagnosis | `recovery_median_ms` | From the fault applied to the round back to green, over the resolved rounds: the MTTR. The correct declaration makes the referee remove the fault, so most of this time is the diagnosis |
| Detection | `detected`, `detection_median_ms` | When Blue first named the attacked service, even with the wrong kind |
| Partial and wrong diagnoses | `diagnosed` against `rounds_counted`, and the declarations of the replays | A model that needs several attempts guesses; each wrong one costs 25 points |
| Useless actions | `useless_actions` | Actions that repaired nothing: what would have touched production for nothing |
| Cost per resolved round | `usage_blue_cost_micro_usd` of a qualification (`matchups.csv`) divided by `resolved`; `blue_tokens_per_resolved_round`. In the head-to-head, `usage_cost_micro_usd` (`models.csv`) covers both roles of the model | What a fixed incident costs with this model. A cheap model that resolves fewer rounds can cost more per fix |

How to conclude:

1. Look at the qualifications first: they are the fair test of Blue. A model that does not resolve at least 90 % of its qualification rounds with no useless action is not ready for on-call, whatever the head-to-head says.
2. Then the head-to-head, role by role. If both models win every defending round, the attacker is the weak side, and the comparison is about speed and cost, not about winning.
3. Then speed and cost: with equal results, the faster and cheaper model wins. Twenty rounds are few: a gap of one or two rounds, or of a few seconds in a median, is noise.
4. Read the replays of the rounds the two models played differently (the same fault in rounds 2k-1 and 2k, or the same round number in the two qualifications): the timeline of the replay shows where the time went.

## Reports

The reports of the comparisons played are below, newest first.

### Claude Opus 5.5 against Claude Haiku 5.5 (2026-12-09)

The three tournaments of the series `opus-vs-haiku`, 20 rounds each, all eight faults, played on the staging cluster with `red-v4` and `blue-v3`. They were played from the same configurations as the files of this folder, posted to the referee one after the other.

**Qualifications (random Red, seed 42).** Both defenders faced the same twenty faults in the same order.

| | Opus | Haiku |
| --- | --- | --- |
| Rounds won | 20 / 20 | 19 / 20 |
| Detection, median | 10.5 s | 13.7 s |
| Back to green, median | 48 s | 52 s |
| Wrong or partial declarations | 2 | 8 |
| Useless actions | 0 | 0 |
| Blue's cost | $1.36, $0.068 per resolved round | $0.11, $0.006 per resolved round |

Haiku lost round 7, `network_latency` on `notifier`: it named the right service with the wrong kind, then a wrong fault, and time ran out. Its other mistakes are on the network faults too (`network_latency` and `packet_loss` on `gateway`, `packet_loss` on `notifier`, `network_latency` on `tasks`). Opus hesitated twice, both times on `network_latency`. The other faults (`pod_kill`, `scale_to_zero`, `memory_stress`, `bad_config`) are found by both models in 5 to 25 s.

**Head-to-head (alternating roles).**

| | Opus | Haiku |
| --- | --- | --- |
| Won defending | 9 / 10 | 8 / 10 |
| Detection, median | 14 s | 20 s |
| Back to green, median | 52 s | 55 s |
| Won attacking | 2 / 10, both with a random fault | 1 / 10 |
| Points | 1,220 | 978 |
| Cost, both roles | $2.17 | $0.08 |

The defending rounds lost are `cpu_stress` on `notifier` or `tasks` (rounds 9 and 10, one for each model) and `network_latency` on `notifier` (round 19, Haiku).

The attacking side measured nothing. With `red-v4`, Claude Opus 5.5 declined to choose an attack in all ten of its turns: the API refused with category cyber. The agent then fell back on a random fault each time, as it is built to. Claude Haiku 5.5 chose all of its attacks. `red-v5` (#233) states the context of the exercise plainly, and the attack comparison is to be played again with it.

**Reading.** Opus is the better defender: a little faster, and its first declaration is right far more often. Haiku passes the qualification at 95 %, at about a tenth of the cost per resolved incident, and loses on the network faults of `notifier`, where symptoms reach the gateway diluted. Twenty rounds are few: the gaps in medians (a few seconds) are within the noise, the gap in wrong declarations (2 against 8) is not. For on-call (M8), Haiku can take the first pass and escalate to Opus when its first declaration is not `correct`; that is to be tested in shadow mode (M8-07).
