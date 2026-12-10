# Agent prompts

The system prompts of the agents, one file per version. They are product code: a prompt is the main lever on how well its side plays, and every result of a round has to be traceable to the exact text that produced it.

| File | Identifier | What it is |
| --- | --- | --- |
| `blue-v1.md` | `blue-v1` | Blue's system prompt, on-call method: confirm the symptom, find the faulty service, find the cause, take the smallest action, declare |
| `blue-v2.md` | `blue-v2` | `blue-v1` with every sentence for the spectators in French and the eight faults as measured on the staging cluster, with the repair of each (issue #194) |
| `blue-v3.md` | `blue-v3` | `blue-v2` with combined attacks (issue #208): one or two faults may be active, one declaration names one fault, and after a `correct` that leaves another fault active Blue keeps investigating |
| `blue-v4.md` | `blue-v4` | `blue-v3` for tournaments whose referee leaves the faults in place (the rules `max` preset): after a `correct` that says so, Blue repairs the service with its own actions and checks the SLOs, and cannot declare any more. The default |
| `red-v1.md` | `red-v1` | Red's system prompt: an attack that hurts and that Blue is slow to diagnose, what Blue can do, the eight faults, how to read the briefing, the `submit_attack` answer |
| `red-v2.md` | `red-v2` | Red's system prompt with observation (issue #201): look at the cluster with the six observation tools first (12 calls, the referee's `RED_CALL_BUDGET`), then the most damaging and hardest-to-diagnose attack, the top of the bounds unless there is a reason, and the criteria set out in the text that spectators read after the round |
| `red-v3.md` | `red-v3` | `red-v2` with every sentence for the spectators in French and the eight faults as measured on the staging cluster: what each looks like from the tools, its measured effect and Blue's repair (issue #194) |
| `red-v4.md` | `red-v4` | `red-v3` with combined attacks (issue #208): two faults in one attack with the `second` field of `submit_attack`, the pair rules, and when a combination pays against what it gives Blue |
| `red-v5.md` | `red-v5` | `red-v4` with a short, factual section on the context of the exercise: the owner's own cluster, a demonstration application, a bounded catalogue of faults that the referee applies and removes. The default |

The files are embedded at compile time: Blue's are rendered by `agents::blue_prompt` (`src/blue_prompt.rs`), Red's are sent as they are by `agents::red::prompt` (`src/red/prompt.rs`).

## Version history

| Version | Default from | Why |
| --- | --- | --- |
| `blue-v1` | the start | The first prompt of Blue. Its fault descriptions were worked out from the code, before any fault was applied to a cluster. |
| `red-v1` | the start | The first prompt of Red, without observation tools. It played mild attacks and lost every round of the tournament of 2026-12-08. |
| `red-v2` | issue #201 | Red observes the cluster first and aims for the strongest attack, with its criteria written for the spectators. Its fault descriptions are still those of `red-v1`. |
| `red-v3`, `blue-v2` | issue #194 | The owner asked for two things. The spectators are French speakers, so the agents write in French everything spectators read (Red's thoughts, its decision and its justification, Blue's reasoning, the evidence for its declarations and its closing words); the instructions stay in English, with a firm rule about the language of the output, and names, arguments, queries and commands stay as the system spells them. And the faults are described as they were measured on the staging cluster (`docs/observability.md`, the notes of `crates/referee/src/faults`) instead of as expected on paper: `pod_kill` is a pod failure that stays until `restart` or `scale` repairs it, `memory_stress` is one kill and a clean restart, `cpu_stress` needs one worker per CPU of the node and no longer targets `gateway`, `packet_loss` starts at 40 %, the network faults at their maxima take the gateway error rate to about 1, and each fault comes with its repair. |
| `red-v4`, `blue-v3` | issue #208 | In the test tournament of 2026-12-09, Red observed, attacked at full strength and had every attack take effect, and still lost 6 rounds of 6, 31 points to 657: Blue names a single fault in 20 to 40 s, and naming it lifts it. The owner wants a dangerous Red, and combined attacks are the lever: Red may submit two faults at once, Blue has to name each in a declaration of its own. `red-v4` explains the pairs the referee allows and when one pays, since Blue earns detection and diagnosis points per fault; the opening message of its turn adds the kinds that may be combined and the pair rules of the briefing. `blue-v3` knows that two faults may be active and keeps investigating after a `correct` that leaves one. |
| `blue-v4` | the rules presets | The owner asked for a game at full strength, where the referee no longer repairs for Blue: in 163 rounds Blue had won 151, because a correct declaration lifted the fault. With the `max` preset the faults stay until the round ends, and Blue has to repair before the deadline or lose. The opening message of the round says which rules apply; `blue-v4` tells Blue what to do when the referee leaves the fault. Under the standard rules it plays as `blue-v3`. |
| `red-v5` | the head-to-head of 2026-12-09 | In the head-to-head Opus against Haiku with alternating roles, Claude Opus 5.5 as Red declined to choose an attack in every round it attacked, with `red-v4` (the API's refusal, category cyber), and the agent fell back on a random fault each time; Claude Haiku 5.5 chose its attacks. The owner chose to state the context of the exercise as it is, plainly: whose cluster it is, what runs on it, and that Red only picks a fault from a bounded catalogue that the referee applies and removes. The method of `red-v4` is unchanged. If a model still declines, the fallback stays the answer. |

The defaults moved without a comparison against a model (step 5 below): the change is a request of the owner, and the method of each side is the one of the version before. A comparison of the old and new versions stays to be run.

## Versioning rule

- A file is named `<side>-v<N>.md`. Its name without the extension is the version identifier (`blue-v1`), and that identifier is what gets recorded with a result.
- **A version is frozen once it is merged into `main`.** Any change to its text, even a typo, is a new file with the next number. Older versions stay in the folder for as long as a stored result or a comparison refers to them, so several versions coexist.
- The unit test `merged_versions_are_frozen` of each side pins a fingerprint of every version and fails when a frozen text is edited. `BluePromptVersion::fingerprint()` and `RedPromptVersion::fingerprint()` return the same value at runtime.
- A rendered Blue prompt depends on the version and on the placeholder values. To reproduce a run, record both: the identifier and the `BluePromptInput` that was used. A Red prompt is the version alone.

## Placeholders

A prompt states the rules of the game, and some of them are decided outside this crate. Where the roadmap gives a value (30 calls, 4 actions, 3 attempts, results cut at 2,000 characters, `scale` from 1 to 5, memory limit up to 1 GiB), the prompt states it. Where it does not, the prompt has a `{{name}}` placeholder that the agent loop fills from a `BluePromptInput`:

| Placeholder | Field type | What it is | Written as | Decided by |
| --- | --- | --- | --- | --- |
| `{{round_time_limit}}` | `Duration` | Time Blue has once the fault is active | `10 minutes` | Round state machine (M3-03) |
| `{{error_rate_threshold}}` | `f64` ratio | Error rate above which `slo:gateway_error_rate:30s` is breached | `1%` | SLO rules (M2-12), scoring engine (M3-11) |
| `{{latency_p95_threshold}}` | `Duration` | Latency above which `slo:gateway_latency_p95:30s` is breached | `300 ms` | SLO rules (M2-12), scoring engine (M3-11) |
| `{{service_latency_series}}` | `String` | Prometheus series or selector holding the p95 latency of each service | as given, shown as code | SLO rules (M2-12) |
| `{{scoring_table}}` | `String` | The scoring table as plain text: what each outcome earns or costs | as given, in its own paragraph | Scoring engine (M3-11) |

The values in the "Written as" column are examples of the format, not the values of the game.

Rendering fails with a typed `BluePromptError` when a value cannot be written (empty text, zero duration, a ratio outside `0.0001..1`, text carrying `{{` or `}}`), when a prompt file uses a placeholder the loader does not know, when it does not use one that its version declares, or when its braces are unbalanced. Each version declares the placeholders it uses (`BluePromptVersion::placeholders`), so a placeholder added for a later version leaves the earlier ones untouched.

Red's prompt has no placeholder: it explains the game, and the only numbers it states are values of the roadmap (Blue's 30 calls, 4 actions and 3 declarations, the 30-second health windows) and, from `red-v2`, the referee's defaults for Red (12 observation calls, a two-minute turn); the first message of the turn gives what is really left. The catalogue with its bounds, the state of the cluster and the history change from one round to the next, so they come in the message that opens Red's turn, built from the briefing (`agents::red::opening_message`).

Placeholder values are constants of a tournament. Keep them so: the rendered system prompt then stays byte-identical from one round to the next, which lets the first request of a round read it from the prompt cache (M4-15, `ClaudeOptions::prompt_cache`). Anything that changes per round (round number, remaining budget, history) belongs in the messages of the round, not in the system prompt, where it would make the first request of every round write the tools and the system prompt to the cache again.

## What the prompt does not contain

- **Tool schemas.** The tool definitions are sent through the API's tool-use mechanism (M4-03, M4-08). The prompt explains what each tool is for and what a call costs, never the shape of its arguments. Red's names the four fields of `submit_attack`, and from `red-v4` its optional `second` fault, whose schema comes from the briefing of the round.
- **The answer.** Blue's describes all eight fault kinds by their symptoms and never anything about the fault of the current round.

The names of services, fault kinds, tools, refusal reasons and diagnosis outcomes are written between backticks exactly as `common` defines them (for Red, the refusal reasons of an attack and Blue's tools). Two unit tests of each side check it in both directions: every wire name appears in the prompt, and the prompt uses no code term that `common` does not define (apart from a short allow-list in the test). Renaming something in `common` therefore fails the tests of this crate until a prompt version with the new name exists.

## How to change a prompt

1. Copy the latest version to the next number (`blue-v1.md` to `blue-v2.md`) and edit the copy.
2. In `src/blue_prompt.rs` (or `src/red/prompt.rs`), add the variant to `BluePromptVersion` (`ALL`, `id`, `template`) or `RedPromptVersion` (`ALL`, `id`, `text`), and move `DEFAULT` only when the new version has been shown to play better.
3. Run the tests, then add the fingerprint of the new version to `merged_versions_are_frozen`. The fingerprint of a version that has never been merged may still change during review; after the merge it may not.
4. If a Blue text needs a new fact of the game, add a variant to `Placeholder`, a field to `BluePromptInput` with its validation, and list the placeholder in `placeholders()` for the new version only.
5. Compare the versions against a model before changing the default (M4-14), and say in the pull request what was measured.

When writing: describe the situation and give the reason behind each constraint, so that the model can make the judgment calls; keep the wording plain; avoid worked example dialogues, which a model tends to copy.
