import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import { actorLabel, formatClock } from "./labels.ts";
import {
  stepPanel,
  type GradeTone,
  type PanelResult,
  type StepPanel,
} from "./panel.ts";
import { stepStatement } from "./statement.ts";
import styles from "./StepCard.module.css";
import type { ReplayStep } from "./steps.ts";
import { stepVerdict, type RoundState } from "./verdict.ts";

const t = messages.replay.panel;

/** The color of a graded diagnosis: the words say the same. */
const GRADE_CLASS: Readonly<Record<GradeTone, string | undefined>> = {
  correct: styles.correct,
  partial: styles.partial,
  wrong: styles.wrong,
  unknown: undefined,
};

/** The line under the call: what came back, colored as on the Live screen. */
function Result({ result }: { result: PanelResult }) {
  switch (result.status) {
    case "running":
      return <>{t.running}</>;
    case "missing":
      return <>{t.noResult}</>;
    case "refused":
      return (
        <>
          <span className={classNames(styles.tag, styles.refused)}>
            {t.refused}
          </span>{" "}
          {result.text}
        </>
      );
    case "error":
      return (
        <span className={styles.error}>
          <span className={styles.label}>{t.error}</span>{" "}
          {result.output === "" ? t.noOutput : result.output}
        </span>
      );
    case "graded":
      return (
        <>
          <span className={classNames(styles.line, GRADE_CLASS[result.tone])}>
            <span className={styles.label}>{result.grade}</span>
            {messages.punctuation.colon}
            {result.detail}
          </span>
          {result.output !== "" && (
            <span className={styles.line}>{result.output}</span>
          )}
        </>
      );
    case "ok":
      return <>{result.output === "" ? t.noOutput : result.output}</>;
  }
}

/** The call sent to the referee and what came back, in Geist Mono. */
function CodePanel({ panel, time }: { panel: StepPanel; time: string }) {
  return (
    <div className={styles.panel}>
      <div className={styles.panelHeader}>
        <span>{panel.type === "call" ? t.call : t.attack}</span>
        <span className={styles.time}>{time}</span>
      </div>
      <pre className={styles.call}>
        {panel.type === "call" ? (
          <>
            <span className={classNames(styles.tag, styles[panel.tag])}>
              {t.tags[panel.tag]}
            </span>{" "}
            {panel.command}
          </>
        ) : (
          <>
            <span className={classNames(styles.tag, styles.attack)}>
              {t.tags.attack}
            </span>{" "}
            {panel.command}
            {panel.why !== null && (
              <span className={styles.line}>{t.why(panel.why)}</span>
            )}
          </>
        )}
      </pre>
      <pre className={styles.result}>
        <VisuallyHidden>{t.result} </VisuallyHidden>
        {panel.type === "call" ? <Result result={panel.result} /> : t.applied}
      </pre>
    </div>
  );
}

interface StepCardProps {
  step: ReplayStep;
  /** Its title (`title.ts`). */
  title: string;
  round: RoundState;
  /** Red's answer sheet, from the summary; `null` until the round is over. */
  attack: unknown;
  className?: string;
}

/**
 * The step on screen (design/DESIGN.md §6.6): its actor, the referee's
 * verdict, its title, what the agent wrote on its way to it, and the call
 * it sent to the referee with what came back. Everything that comes from
 * the log is rendered as text.
 */
export function StepCard({
  step,
  title,
  round,
  attack,
  className,
}: StepCardProps) {
  const titleId = useId();
  const verdict = stepVerdict(step, round);
  const statement = stepStatement(step, attack);
  const panel = stepPanel(step, round.over);

  return (
    <Card
      as="section"
      aria-labelledby={titleId}
      className={classNames(styles.card, className)}
    >
      <div className={styles.top}>
        <span className={styles.actor}>
          <span
            className={classNames(styles.chip, styles[step.actor])}
            aria-hidden="true"
          />
          {actorLabel(step.actor)}
        </span>
        <span className={classNames(styles.verdict, styles[verdict.tone])}>
          {verdict.label}
        </span>
      </div>
      <h2 id={titleId} className={styles.title}>
        {title}
      </h2>
      <p
        className={classNames(
          styles.statement,
          statement.kind === "none" && styles.empty,
        )}
      >
        {statement.text}
      </p>
      {panel !== null && (
        <CodePanel panel={panel} time={formatClock(step.offset_ms)} />
      )}
    </Card>
  );
}
