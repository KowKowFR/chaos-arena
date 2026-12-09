import { memo, useId, useState } from "react";
import { previewOutput } from "../../../format/text.ts";
import { messages } from "../../../i18n/index.ts";
import type { ToolCallLive } from "../../../live/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import styles from "./BlueSearches.module.css";
import {
  attemptsLeftLabel,
  faultLabel,
  gradeLabel,
  inline,
  reasonLabel,
} from "./labels.ts";
import { searchEntry, type SearchOutcome } from "./searchEntry.ts";

const t = messages.live.searches;

interface OutputProps {
  /** The output of the tool, already made safe to print. */
  text: string;
  /** Called when the reader opens the whole output. */
  onExpand: () => void;
}

/**
 * The output of a tool: its first lines, and a button for the rest. Always
 * a text node: whatever the output holds, it is never parsed as markup.
 */
function Output({ text, onExpand }: OutputProps) {
  const [expanded, setExpanded] = useState(false);
  const outputId = useId();
  if (text === "") {
    return <span>{t.noOutput}</span>;
  }
  const { shown, hidden } = previewOutput(text);

  return (
    <>
      <samp id={outputId} className={styles.output}>
        {expanded || hidden === 0 ? text : `${shown}…`}
      </samp>
      {hidden > 0 && (
        <button
          type="button"
          className={styles.more}
          aria-expanded={expanded}
          aria-controls={outputId}
          onClick={() => {
            if (!expanded) {
              onExpand();
            }
            setExpanded(!expanded);
          }}
        >
          {expanded ? t.showLess : t.showAll(hidden)}
        </button>
      )}
    </>
  );
}

interface ResultProps {
  outcome: SearchOutcome;
  onExpand: () => void;
}

/** The line under a command: what the referee answered. */
function Result({ outcome, onExpand }: ResultProps) {
  switch (outcome.status) {
    case "pending":
      return <span>{t.running}</span>;
    case "missing":
      return <span>{t.noResult}</span>;
    case "refused":
      return (
        <span>
          <span className={classNames(styles.tag, styles.refusedTag)}>
            {t.refused}
          </span>{" "}
          {t.refusal(reasonLabel(outcome.reason), outcome.message)}
        </span>
      );
    case "error":
      return (
        <>
          <span className={styles.label}>{t.error}</span>{" "}
          <Output text={outcome.output} onExpand={onExpand} />
        </>
      );
    case "graded": {
      const {
        diagnosis,
        outcome: grade,
        attempt,
        attempts_left,
      } = outcome.graded;
      return (
        <>
          <span className={styles.grade}>
            <span className={styles.label}>{gradeLabel(grade)}</span>
            {messages.punctuation.colon}
            {t.diagnosis(
              faultLabel(diagnosis?.kind),
              inline(diagnosis?.service, 60),
            )}
            {" · "}
            {t.attempt(inline(attempt, 6))}
            {" · "}
            {attemptsLeftLabel(attempts_left)}
          </span>
          {outcome.output !== "" && (
            <span className={styles.said}>
              <Output text={outcome.output} onExpand={onExpand} />
            </span>
          )}
        </>
      );
    }
    case "ok":
      return <Output text={outcome.output} onExpand={onExpand} />;
  }
}

/** The class that colors the result line; the words say the same. */
function resultTone(outcome: SearchOutcome): string | undefined {
  switch (outcome.status) {
    case "error":
      return styles.error;
    case "graded":
      return gradeTone(outcome.graded.outcome);
    default:
      return undefined;
  }
}

function gradeTone(grade: string): string | undefined {
  switch (grade) {
    case "correct":
      return styles.correct;
    case "partial":
      return styles.partial;
    case "wrong":
      return styles.wrong;
    default:
      return undefined;
  }
}

interface SearchRowProps {
  /** The call and its result, as the live store holds them. */
  entry: ToolCallLive;
  /** Start of the round clock, in milliseconds since the epoch. */
  openedAtMs: number | null;
  /** Whether the round is finished: a call without a result stays so. */
  roundOver: boolean;
  /** Called when the reader opens a whole output. */
  onExpand: () => void;
}

/**
 * One tool call of Blue (design/reference/03-live.dc.html): its time on the
 * round clock, its kind tag, the command, and under them what came back.
 *
 * Memoized on the entry of the store, which keeps its identity until its
 * result arrives: a new call renders one line, not the whole log.
 */
export const SearchRow = memo(function SearchRow({
  entry,
  openedAtMs,
  roundOver,
  onExpand,
}: SearchRowProps) {
  const { at, clock, tag, command, outcome } = searchEntry(
    entry,
    openedAtMs,
    roundOver,
  );
  const refused = outcome.status === "refused";

  return (
    <li className={`ca-up ${styles.entry}`}>
      <div className={styles.call}>
        <time className={styles.time} dateTime={at}>
          {clock ?? (
            <>
              <span aria-hidden="true">{t.noClock}</span>
              <VisuallyHidden>{t.noClockLabel}</VisuallyHidden>
            </>
          )}
        </time>
        <span className={classNames(styles.tag, styles[tag])}>
          {t.tags[tag]}
        </span>
        <code className={classNames(styles.command, refused && styles.notRun)}>
          {command}
        </code>
      </div>
      <div className={classNames(styles.result, resultTone(outcome))}>
        {!refused && (
          <span className={styles.arrow} aria-hidden="true">
            →
          </span>
        )}
        <div className={styles.body}>
          <Result outcome={outcome} onExpand={onExpand} />
        </div>
      </div>
    </li>
  );
});
