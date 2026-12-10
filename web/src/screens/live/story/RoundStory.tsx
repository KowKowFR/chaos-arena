import { useId } from "react";
import { Link, useSearchParams } from "react-router";
import { callText, serviceOfArgs } from "../../../fight/callouts.ts";
import { messages } from "../../../i18n/index.ts";
import {
  selectAttackedAt,
  selectCurrentRoundId,
  selectDiagnoses,
  selectOpenedAt,
  selectToolCalls,
  useLive,
} from "../../../live/index.ts";
import { Card } from "../../../ui/Card.tsx";
import { Jargon } from "../../../ui/Jargon.tsx";
import styles from "./RoundStory.module.css";
import { searchFor, stepAnchor } from "./viewMode.ts";

const t = messages.live.story;

/** « 1:04 » from the opening of the round. */
function clock(openedAt: string | null, at: string): string {
  if (openedAt === null) {
    return "";
  }
  const seconds = Math.max(
    0,
    Math.round((Date.parse(at) - Date.parse(openedAt)) / 1000),
  );
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

type Line = {
  key: string;
  at: string;
  text: string;
  tone: "red" | "blue" | "neutral";
  /** The step of the technical view this line is about. */
  anchor: string | null;
};

/**
 * What happens in the round, in plain French, one line per moment: Red's
 * attack (still secret), each move of Blue, each diagnosis. A line opens
 * the technical view on its step.
 */
export function RoundStory() {
  const titleId = useId();
  const [params] = useSearchParams();
  const round = useLive(selectCurrentRoundId);
  const openedAt = useLive(selectOpenedAt(round));
  const attackedAt = useLive(selectAttackedAt(round));
  const calls = useLive(selectToolCalls(round, "blue"));
  const diagnoses = useLive(selectDiagnoses(round));

  const lines: Line[] = [];
  if (attackedAt !== null) {
    lines.push({
      key: "attack",
      at: attackedAt,
      text: t.attack,
      tone: "red",
      anchor: null,
    });
  }
  for (const entry of calls) {
    if (entry.call.tool === "declare") {
      continue;
    }
    lines.push({
      key: `call-${entry.seq}`,
      at: entry.at,
      text: `${messages.fight.blueShort} ${callText({
        tool: entry.call.tool,
        service: serviceOfArgs(entry.call.args),
        refused: entry.call.verdict.status === "refused",
      })}`,
      tone: "blue",
      anchor: stepAnchor("blue", entry.seq),
    });
  }
  for (const diagnosis of diagnoses) {
    const call = calls.find((entry) => entry.call.id === diagnosis.callId);
    lines.push({
      key: `diagnosis-${diagnosis.seq}`,
      at: diagnosis.at,
      text: t.diagnosis[diagnosis.graded.outcome],
      tone: "blue",
      anchor: call === undefined ? null : stepAnchor("blue", call.seq),
    });
  }
  lines.sort((a, b) => a.at.localeCompare(b.at));
  const technical = searchFor(params, "technical");

  return (
    <Card as="section" aria-labelledby={titleId} className={styles.card}>
      <h2 id={titleId} className={styles.title}>
        {t.title}
      </h2>
      <p className={styles.hint}>{t.hint}</p>
      {lines.length === 0 ? (
        <p className={styles.empty}>{t.empty}</p>
      ) : (
        <ol className={styles.lines} role="list">
          {lines.map((line) => (
            <li key={line.key} className={styles[line.tone]}>
              <span className={styles.clock}>{clock(openedAt, line.at)}</span>
              <span className={styles.text}>
                <Jargon text={line.text} />
              </span>
              {line.anchor !== null && (
                <Link
                  className={styles.more}
                  to={{ search: technical, hash: `#${line.anchor}` }}
                >
                  {t.details}
                </Link>
              )}
            </li>
          ))}
        </ol>
      )}
    </Card>
  );
}
