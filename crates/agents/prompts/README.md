# Agent prompts

The system prompts of the agents, one file per version. They are product code: the Blue prompt is the main lever on how well Blue plays, and every result of a round has to be traceable to the exact text that produced it.

| File | Identifier | What it is |
| --- | --- | --- |
| `blue-v1.md` | `blue-v1` | Blue's system prompt, on-call method: confirm the symptom, find the faulty service, find the cause, take the smallest action, declare |

The files are embedded at compile time and rendered by `agents::blue_prompt` (`src/blue_prompt.rs`).

## Versioning rule

- A file is named `<side>-v<N>.md`. Its name without the extension is the version identifier (`blue-v1`), and that identifier is what gets recorded with a result.
- **A version is frozen once it is merged into `main`.** Any change to its text, even a typo, is a new file with the next number. Older versions stay in the folder for as long as a stored result or a comparison refers to them, so several versions coexist.
- The unit test `merged_versions_are_frozen` pins a fingerprint of every version and fails when a frozen text is edited. `BluePromptVersion::fingerprint()` returns the same value at runtime.
- A rendered prompt depends on the version and on the placeholder values. To reproduce a run, record both: the identifier and the `BluePromptInput` that was used.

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

Placeholder values are constants of a tournament. Keep them so: the rendered system prompt then stays byte-identical from one round to the next, which is what makes it cacheable (M4-15). Anything that changes per round (round number, remaining budget, history) belongs in the messages of the round, not in the system prompt.

## What the prompt does not contain

- **Tool schemas.** The tool definitions are sent through the API's tool-use mechanism (M4-03, M4-08). The prompt explains what each tool is for and what a call costs, never the shape of its arguments.
- **The answer.** It describes all eight fault kinds by their symptoms and never anything about the fault of the current round.

The names of services, fault kinds, tools, refusal reasons and diagnosis outcomes are written between backticks exactly as `common` defines them. Two unit tests check it in both directions: every wire name appears in the prompt, and the prompt uses no code term that `common` does not define (apart from a short allow-list in the test). Renaming something in `common` therefore fails the tests of this crate until a prompt version with the new name exists.

## How to change a prompt

1. Copy the latest version to the next number (`blue-v1.md` to `blue-v2.md`) and edit the copy.
2. In `src/blue_prompt.rs`, add the variant to `BluePromptVersion` (`ALL`, `id`, `template`) and move `DEFAULT` only when the new version has been shown to play better.
3. Run the tests, then add the fingerprint of the new version to `merged_versions_are_frozen`. The fingerprint of a version that has never been merged may still change during review; after the merge it may not.
4. If the text needs a new fact of the game, add a variant to `Placeholder`, a field to `BluePromptInput` with its validation, and list the placeholder in `placeholders()` for the new version only.
5. Compare the versions against a model before changing the default (M4-14), and say in the pull request what was measured.

When writing: describe the situation and give the reason behind each constraint, so that the model can make the judgment calls; keep the wording plain; avoid worked example dialogues, which a model tends to copy.
