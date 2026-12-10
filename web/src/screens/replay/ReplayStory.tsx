import { useId } from "react";
import { Link, useSearchParams } from "react-router";
import { callText, serviceOfArgs } from "../../fight/callouts.ts";
import { messages } from "../../i18n/index.ts";
import { Card } from "../../ui/Card.tsx";
import { Jargon } from "../../ui/Jargon.tsx";
import { searchFor } from "../live/story/viewMode.ts";
import { actorLabel, formatClock } from "./labels.ts";
import { STEP_PARAM } from "./player.ts";
import styles from "../live/story/RoundStory.module.css";
import type { ReplayStep } from "./steps.ts";

const t = messages.live.story;

/** A step in everyday words: what Blue did, or the title of the step. */
function plain(step: ReplayStep, title: string): string {
  if (step.type === "tool_call" && step.call.tool !== "declare") {
    return `${actorLabel(step.actor)} : ${callText({
      tool: step.call.tool,
      service: serviceOfArgs(step.call.args),
      refused: step.call.verdict.status === "refused",
    })}`;
  }
  return `${actorLabel(step.actor)} : ${title}`;
}

/**
 * The replayed round in plain words, one line per step; « Détails » opens
 * the technical view on that step.
 */
export function ReplayStory({
  steps,
  titles,
  className,
}: {
  steps: readonly ReplayStep[];
  titles: readonly string[];
  className?: string;
}) {
  const titleId = useId();
  const [params] = useSearchParams();
  const tone = (step: ReplayStep) =>
    step.actor === "red"
      ? styles.red
      : step.actor === "blue"
        ? styles.blue
        : undefined;
  return (
    <Card
      as="section"
      aria-labelledby={titleId}
      className={`${styles.card} ${className ?? ""}`}
    >
      <h2 id={titleId} className={styles.title}>
        {t.replayTitle}
      </h2>
      <p className={styles.hint}>{t.hint}</p>
      <ol className={styles.lines} role="list">
        {steps.map((step, index) => {
          const technical = new URLSearchParams(searchFor(params, "technical"));
          technical.set(STEP_PARAM, String(index + 1));
          return (
            <li key={step.key} className={tone(step)}>
              <span className={styles.clock}>
                {formatClock(step.offset_ms)}
              </span>
              <span className={styles.text}>
                <Jargon text={plain(step, titles[index] ?? "")} />
              </span>
              <Link className={styles.more} to={`?${technical.toString()}`}>
                {t.details}
              </Link>
            </li>
          );
        })}
      </ol>
    </Card>
  );
}
