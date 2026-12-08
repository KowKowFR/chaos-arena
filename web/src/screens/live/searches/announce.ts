/**
 * What a screen reader is told when the terminal changes.
 *
 * The terminal is a log, but it is not left to announce itself: an output
 * can be 2,000 characters of pod listings. One short sentence is said per
 * change instead, and the log is there to be read at the listener's pace:
 * - a call is announced when the referee rules on it, by the name of its
 *   tool, and a refusal with its reason;
 * - of the results, only a failure and a graded diagnosis are announced;
 * - several changes received together are counted, not listed.
 */
import { messages } from "../../../i18n/index.ts";
import type { ToolCallLive } from "../../../live/index.ts";
import {
  attemptsLeftLabel,
  gradeLabel,
  inline,
  reasonLabel,
} from "./labels.ts";

const t = messages.live.searches.announce;

/** A tool name as it is said: an unknown one is chosen by a model. */
function spoken(tool: unknown): string {
  return inline(tool, 40);
}

/**
 * The sentence for the change from `previous` to `next`, two states of the
 * calls of one round, oldest first. Empty when nothing is worth saying.
 */
export function announcement(
  previous: readonly ToolCallLive[],
  next: readonly ToolCallLive[],
): string {
  const lastSeq = previous.at(-1)?.seq ?? -1;
  const wasPending = new Set(
    previous.filter((entry) => entry.result === null).map((entry) => entry.seq),
  );
  const added = next.filter((entry) => entry.seq > lastSeq);
  const answered = next.filter(
    (entry) =>
      entry.result !== null &&
      (entry.seq > lastSeq || wasPending.has(entry.seq)),
  );
  const sentences: string[] = [];

  const latest = added.at(-1);
  if (latest !== undefined) {
    const { tool, verdict } = latest.call;
    if (added.length > 1) {
      sentences.push(t.calledMany(added.length, spoken(tool)));
    } else if (verdict.status === "refused") {
      sentences.push(t.refused(spoken(tool), reasonLabel(verdict.reason)));
    } else {
      sentences.push(t.called(spoken(tool)));
    }
  }

  const failed = answered.filter((entry) => entry.result?.is_error === true);
  if (failed.length === 1) {
    sentences.push(t.failed(spoken(failed[0].call.tool)));
  } else if (failed.length > 1) {
    sentences.push(t.failedMany(failed.length));
  }

  for (const entry of answered) {
    const graded = entry.result?.diagnosis;
    if (entry.result?.is_error !== true && graded) {
      sentences.push(
        t.graded(
          gradeLabel(graded.outcome),
          attemptsLeftLabel(graded.attempts_left),
        ),
      );
    }
  }

  return sentences.join(" ");
}
