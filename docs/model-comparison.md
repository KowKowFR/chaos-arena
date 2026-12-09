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
| Cost per resolved round | `usage_cost_micro_usd` divided by `won_defending` (`models.csv`); `blue_tokens_per_resolved_round` | What a fixed incident costs with this model, in millionths of a dollar. A cheap model that resolves fewer rounds can cost more per fix |

How to conclude:

1. Look at the qualifications first: they are the fair test of Blue. A model that does not resolve at least 90 % of its qualification rounds with no useless action is not ready for on-call, whatever the head-to-head says.
2. Then the head-to-head, role by role. If both models win every defending round, the attacker is the weak side, and the comparison is about speed and cost, not about winning.
3. Then speed and cost: with equal results, the faster and cheaper model wins. Twenty rounds are few: a gap of one or two rounds, or of a few seconds in a median, is noise.
4. Read the replays of the rounds the two models played differently (the same fault in rounds 2k-1 and 2k, or the same round number in the two qualifications): the timeline of the replay shows where the time went.

## Reports

The reports of the comparisons played are below, newest first.
