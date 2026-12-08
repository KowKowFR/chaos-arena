import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { useCycle } from "../../motion/useTicker.ts";
import type { UsageCall } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { formatCount, formatUsd } from "../../ui/format.ts";
import blocks from "./blocks.module.css";
import { formatTime, tokensOf } from "./format.ts";
import type { ModelNames } from "./models.ts";
import styles from "./RecentCalls.module.css";

const t = messages.usage;

/** Rows on screen at a time, as the mockup. */
export const VISIBLE_CALLS = 6;

/** The list moves on by one call this often, as the mockup (30 × 40 ms). */
export const ROTATION_MS = 1_200;

interface RotatingCallsProps {
  calls: readonly UsageCall[];
  nameOf: (model: string) => string;
  rotate: boolean;
}

/**
 * The six rows on screen. With more calls than that, the window moves on
 * by one call every {@link ROTATION_MS} and starts over after the oldest.
 * Hidden from assistive technology, which reads the whole list instead.
 */
function RotatingCalls({ calls, nameOf, rotate }: RotatingCallsProps) {
  const start = useCycle(calls.length, ROTATION_MS, rotate);
  const shown =
    calls.length <= VISIBLE_CALLS
      ? calls
      : Array.from(
          { length: VISIBLE_CALLS },
          (_, index) => calls[(start + index) % calls.length],
        );

  return (
    <ol className={styles.list} aria-hidden="true">
      {shown.map((call) => (
        <li key={call.seq} className={`ca-up ${styles.call}`}>
          <span className={classNames(styles.dot, styles[call.usage.side])} />
          <span className={styles.what}>
            {t.calls.call(t.sides[call.usage.side], nameOf(call.usage.model))}
          </span>
          <span className={`tabular-nums ${styles.tokens}`}>
            {t.calls.tokens(formatCount(tokensOf(call.usage)))}
          </span>
          <span className={`tabular-nums ${styles.cost}`}>
            {formatUsd(call.usage.cost_micro_usd)}
          </span>
        </li>
      ))}
    </ol>
  );
}

interface RecentCallsProps {
  /** `recent_calls` of the report and of the stream: newest first. */
  calls: readonly UsageCall[];
  names: ModelNames;
  /** Whether the stream is open: the live dot. */
  live: boolean;
  /** Whether the rows may move: on screen, in a visible tab, motion allowed. */
  rotate: boolean;
}

/**
 * Recent calls (design/DESIGN.md §6.7): the latest model calls of the
 * period, rotating as in the mockup. A usage record has no label (what the
 * agent was doing), so a row names the side, the model and the tokens
 * (docs/read-api.md, open point 24), then what the call cost: the agent's
 * estimate, under the amber badge of the title.
 *
 * The rotation is not announced: the moving rows are hidden from assistive
 * technology, which gets every call, newest first, in a list that only
 * changes when a call arrives. A new call puts the window back at the top.
 */
export function RecentCalls({ calls, names, live, rotate }: RecentCallsProps) {
  const titleId = useId();
  const nameOf = (model: string) => names.get(model) ?? model;
  const newest = calls[0];

  return (
    <Card
      as="section"
      className={classNames(blocks.card, styles.card)}
      aria-labelledby={titleId}
    >
      <div className={blocks.titleRow}>
        <h2 id={titleId} className={blocks.title}>
          {t.calls.title}
        </h2>
        <span className={styles.status}>
          {newest !== undefined && (
            <Badge tone="amber" className={blocks.estimate}>
              {t.estimate}
            </Badge>
          )}
          {live && (
            <span className={`ca-live ${styles.liveDot}`}>
              <span className={blocks.visuallyHidden}>{t.calls.live}</span>
            </span>
          )}
        </span>
      </div>
      {newest === undefined ? (
        <p className={blocks.empty}>{t.calls.empty}</p>
      ) : (
        <>
          <RotatingCalls
            key={newest.seq}
            calls={calls}
            nameOf={nameOf}
            rotate={rotate && calls.length > VISIBLE_CALLS}
          />
          <ol className={blocks.visuallyHidden} aria-label={t.calls.listLabel}>
            {calls.map((call) => (
              <li key={call.seq}>
                {t.calls.full(
                  t.sides[call.usage.side],
                  nameOf(call.usage.model),
                  formatCount(tokensOf(call.usage)),
                  formatUsd(call.usage.cost_micro_usd),
                  formatTime(call.at),
                )}
              </li>
            ))}
          </ol>
        </>
      )}
    </Card>
  );
}
