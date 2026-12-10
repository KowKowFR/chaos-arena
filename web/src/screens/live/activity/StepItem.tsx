import { stepAnchor } from "../story/viewMode.ts";
import { memo } from "react";
import { messages } from "../../../i18n/index.ts";
import type { Score, Side } from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import { formatUsd } from "../../../ui/format.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import {
  attemptsLeftLabel,
  faultLabel,
  gradeLabel,
  inline,
  reasonLabel,
} from "../searches/labels.ts";
import type { SearchOutcome } from "../searches/searchEntry.ts";
import styles from "./Activity.module.css";
import { Output } from "./Output.tsx";
import type { Declaration, SealedStep, Step, Verdict } from "./steps.ts";

const t = messages.live.activity;
const words = messages.live.searches;
const SIDES: readonly Side[] = ["blue", "red"];

/** The time of a step on the round clock, or a dash read as "not known". */
export function StepTime({ at, clock }: { at: string; clock: string | null }) {
  return (
    <time className={styles.time} dateTime={at}>
      {clock ?? (
        <>
          <span aria-hidden="true">{words.noClock}</span>
          <VisuallyHidden>{words.noClockLabel}</VisuallyHidden>
        </>
      )}
    </time>
  );
}

const VERDICT_TONES: Record<Verdict, string | undefined> = {
  running: styles.neutral,
  allowed: styles.allowed,
  refused: styles.refused,
  failed: styles.refused,
  missing: styles.neutral,
};

/** The referee's word on a step, as a small pill. */
function VerdictPill({ verdict }: { verdict: Verdict }) {
  return (
    <span className={classNames(styles.pill, VERDICT_TONES[verdict])}>
      {t.verdicts[verdict]}
    </span>
  );
}

function signed(points: number): string {
  return points > 0 ? `+${points}` : `−${Math.abs(points)}`;
}

/** "+20 Blue · −5 Red": the points of the round a step moved. */
function ScoreDelta({ delta }: { delta: Score }) {
  const moved = SIDES.filter((side) => delta[side] !== 0);
  return (
    <span className={styles.points}>
      <VisuallyHidden>
        {t.pointsLabel}
        {messages.punctuation.colon}
      </VisuallyHidden>
      {moved.map((side, index) => (
        <span key={side} className={styles[`${side}Points`]}>
          {index > 0 && <span aria-hidden="true"> · </span>}
          {t.points(messages.live.agents.name[side], signed(delta[side]))}
        </span>
      ))}
    </span>
  );
}

/** What the thinking behind a step cost, when it cost something. */
function Cost({ microUsd }: { microUsd: number }) {
  return (
    <span className={styles.cost} title={t.costLabel}>
      <VisuallyHidden>
        {t.costLabel}
        {messages.punctuation.colon}
      </VisuallyHidden>
      {formatUsd(microUsd)}
    </span>
  );
}

interface ResultProps {
  outcome: SearchOutcome;
  onExpand: () => void;
}

/** What came back from the referee, under the command. */
function Result({ outcome, onExpand }: ResultProps) {
  switch (outcome.status) {
    case "pending":
      return <span>{words.running}</span>;
    case "missing":
      return <span>{words.noResult}</span>;
    case "refused":
      return (
        <span className={styles.refusal}>
          {words.refusal(reasonLabel(outcome.reason), outcome.message)}
        </span>
      );
    case "error":
      return (
        <span className={styles.failure}>
          <Output text={outcome.output} onExpand={onExpand} />
        </span>
      );
    case "graded":
    case "ok":
      return <Output text={outcome.output} onExpand={onExpand} />;
  }
}

const GRADE_TONES: Record<string, string | undefined> = {
  correct: styles.allowed,
  partial: styles.partial,
  wrong: styles.refused,
};

/** What Blue declared, the evidence it gave, and the grade. */
function DeclarationBlock({
  declaration,
  reason,
}: {
  declaration: Declaration;
  reason: string;
}) {
  const { graded, evidence, evidenceCount } = declaration;
  const claim = t.declaration.claim(
    faultLabel(declaration.kind),
    inline(declaration.service, 60),
  );

  return (
    <dl className={styles.declaration}>
      <div className={styles.fact}>
        <dt>{t.declaration.title}</dt>
        <dd className={styles.claim}>{claim}</dd>
      </div>
      <div className={styles.fact}>
        <dt>{t.declaration.evidence}</dt>
        <dd className={styles.reasonText}>
          {reason === "" ? t.declaration.noReason : reason}
        </dd>
      </div>
      <div className={styles.fact}>
        <dt>{t.declaration.basedOn}</dt>
        <dd>
          {evidence.length === 0 ? (
            t.declaration.noObservation
          ) : (
            <ul className={styles.evidence} role="list">
              {evidence.map((item) => (
                <li key={item.seq}>
                  <span className={classNames(styles.tag, styles[item.tag])}>
                    {words.tags[item.tag]}
                  </span>{" "}
                  <code className={styles.inlineCommand}>{item.command}</code>
                </li>
              ))}
              {evidenceCount > evidence.length && (
                <li className={styles.mutedText}>
                  {t.declaration.more(evidenceCount - evidence.length)}
                </li>
              )}
            </ul>
          )}
        </dd>
      </div>
      <div className={styles.fact}>
        <dt>{t.declaration.grade}</dt>
        <dd>
          {graded === null ? (
            <span className={styles.mutedText}>{t.declaration.awaiting}</span>
          ) : (
            <>
              <span
                className={classNames(
                  styles.pill,
                  GRADE_TONES[String(graded.outcome)],
                )}
              >
                {gradeLabel(graded.outcome)}
              </span>{" "}
              <span className={styles.mutedText}>
                {words.attempt(inline(graded.attempt, 6))}
                {" · "}
                {attemptsLeftLabel(graded.attempts_left)}
              </span>
            </>
          )}
        </dd>
      </div>
    </dl>
  );
}

interface StepItemProps {
  step: Step;
  side: Side;
  /** Called when the reader opens a whole output. */
  onExpand: () => void;
}

/**
 * One step of an agent: its time, kind and verdict, the points it moved
 * and what it cost; why the agent made it; the command; what came back.
 * A declaration adds what was declared, on what evidence, and its grade.
 *
 * Memoized: a step is rebuilt only when its call or its result changes.
 */
export const StepItem = memo(
  function StepItem({ step, side, onExpand }: StepItemProps) {
    const { declaration, reason, verdict } = step;
    const notRun = verdict === "refused";

    return (
      <li
        id={stepAnchor(side, step.seq)}
        className={classNames("ca-up", styles.step, styles[`${side}Step`])}
      >
        <div className={styles.meta}>
          <StepTime at={step.at} clock={step.clock} />
          <span className={classNames(styles.tag, styles[step.tag])}>
            {words.tags[step.tag]}
          </span>
          <VerdictPill verdict={verdict} />
          <span className={styles.spacer} />
          {step.scoreDelta !== null && <ScoreDelta delta={step.scoreDelta} />}
          {step.spentMicroUsd > 0 && <Cost microUsd={step.spentMicroUsd} />}
        </div>
        {reason !== "" && declaration === null && (
          <p className={styles.reason}>
            <VisuallyHidden>
              {t.reasonLabel}
              {messages.punctuation.colon}
            </VisuallyHidden>
            <span className={styles.reasonText}>{reason}</span>
          </p>
        )}
        <p className={styles.commandLine}>
          <VisuallyHidden>
            {t.commandLabel}
            {messages.punctuation.colon}
          </VisuallyHidden>
          <span className={styles.prompt} aria-hidden="true">
            $
          </span>
          <code className={classNames(styles.command, notRun && styles.notRun)}>
            {step.command}
          </code>
        </p>
        {declaration !== null ? (
          <DeclarationBlock declaration={declaration} reason={reason} />
        ) : (
          <div className={styles.result}>
            <VisuallyHidden>
              {t.resultLabel}
              {messages.punctuation.colon}
            </VisuallyHidden>
            <Result outcome={step.outcome} onExpand={onExpand} />
          </div>
        )}
      </li>
    );
  },
  (previous, next) =>
    previous.side === next.side &&
    previous.onExpand === next.onExpand &&
    sameStep(previous.step, next.step),
);

/** Whether two builds of a step would render the same. */
function sameStep(a: Step, b: Step): boolean {
  return (
    a.seq === b.seq &&
    a.clock === b.clock &&
    a.verdict === b.verdict &&
    a.outcome.status === b.outcome.status &&
    a.scoreDelta?.red === b.scoreDelta?.red &&
    a.scoreDelta?.blue === b.scoreDelta?.blue &&
    a.spentMicroUsd === b.spentMicroUsd &&
    a.reason === b.reason &&
    a.declaration?.graded === b.declaration?.graded &&
    a.declaration?.evidenceCount === b.declaration?.evidenceCount
  );
}

/** A step of a sealed side: when, and whether it observed or acted. */
export const SealedStepItem = memo(function SealedStepItem({
  step,
}: {
  step: SealedStep;
}) {
  return (
    <li className={classNames("ca-up", styles.step, styles.redStep)}>
      <div className={styles.meta}>
        <StepTime at={step.at} clock={step.clock} />
        <span className={styles.sealedTitle}>{t.sealed[step.mode]}</span>
        <span
          className={classNames(
            styles.pill,
            step.status === "refused" ? styles.refused : styles.neutral,
          )}
        >
          {t.sealed.status[step.status]}
        </span>
      </div>
      <p className={classNames(styles.commandLine, styles.masked)}>
        <span aria-hidden="true">{t.sealed.masked}</span>
        <VisuallyHidden>{t.sealed.maskedLabel}</VisuallyHidden>
      </p>
    </li>
  );
});
