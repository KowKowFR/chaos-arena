import type { ReactNode } from "react";
import { messages } from "../../../i18n/index.ts";
import {
  selectAgentCost,
  selectAgentUsage,
  selectAllowedToolCalls,
  selectAttackedAt,
  selectPhase,
  selectRefusedToolCalls,
  selectToolCalls,
  useLive,
} from "../../../live/index.ts";
import type { RoundId, Side } from "../../../types/index.ts";
import { Badge } from "../../../ui/Badge.tsx";
import { classNames } from "../../../ui/classNames.ts";
import { formatUsd } from "../../../ui/format.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { attackStage } from "./attack.ts";
import styles from "./AgentStats.module.css";
import {
  countActions,
  formatCount,
  formatDuration,
  totalInputTokens,
} from "./stats.ts";

const t = messages.live.agents;

/** What Blue may spend in one round, when it is known. */
export type BlueLimits = {
  /** Tool calls of any kind, refused ones included (30 by default). */
  calls: number | null;
  /** Allowed actions (4 by default). */
  actions: number | null;
};

const UNKNOWN_LIMITS: BlueLimits = { calls: null, actions: null };

interface StatProps {
  label: string;
  /** `null` while there is no round: a dash. */
  children: ReactNode | null;
  /** More about the value, for a pointer that rests on it. */
  title?: string;
}

/** A value, or a dash that says there is none yet. */
function Value({ children }: { children: ReactNode | null }) {
  return children === null ? (
    <>
      <span aria-hidden="true">{t.empty}</span>
      <VisuallyHidden>{t.stats.none}</VisuallyHidden>
    </>
  ) : (
    children
  );
}

function Stat({ label, children, title }: StatProps) {
  return (
    <div className={styles.stat}>
      <dt className={styles.label}>{label}</dt>
      <dd
        className={classNames(
          "tabular-nums",
          styles.value,
          children === null && styles.empty,
        )}
        title={title}
      >
        <Value>{children}</Value>
      </dd>
    </div>
  );
}

interface CostProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
  side: Side;
}

/**
 * What the side's model calls of the round on screen cost, as the agents
 * estimate them (`selectAgentCost`): a row of its own under the four
 * numbers, marked as an estimate. It counts from $0.00 in each round,
 * moves with every `llm.usage` event of the side, and renders then only.
 *
 * Red's cost is shown as it grows: it says how much Red's model is used,
 * not what it plans.
 */
function Cost({ roundId, side }: CostProps) {
  const cost = useLive(selectAgentCost(roundId, side));

  return (
    <div className={styles.cost}>
      <dt className={styles.costLabel}>
        <span aria-hidden="true">{t.cost.label}</span>
        <span aria-hidden="true">
          <Badge tone="amber" className={styles.estimate}>
            {t.cost.estimate}
          </Badge>
        </span>
        <VisuallyHidden>{t.cost.spoken(t.name[side])}</VisuallyHidden>
      </dt>
      <dd
        className={classNames(
          "tabular-nums",
          styles.value,
          styles.costValue,
          cost === null && styles.empty,
        )}
      >
        <Value>{cost === null ? null : formatUsd(cost)}</Value>
      </dd>
    </div>
  );
}

/** `used`, or `used / limit` once the limit is known. */
function quota(used: number, limit: number | null): string {
  return limit === null
    ? formatCount(used)
    : t.stats.quota(formatCount(used), formatCount(limit));
}

interface AgentStatsProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
  side: Side;
  /**
   * Blue's budget for "12 / 30" and "1 / 4". Neither the stream nor the
   * API serves it yet (it is `blue_budget` in the configuration of the
   * tournament), so the card passes nothing and shows the counts alone:
   * a limit the referee may not apply is not shown.
   */
  limits?: BlueLimits;
}

/**
 * The numbers under the terminal of an agent card (design/DESIGN.md §6.4,
 * item 2): input and output tokens, then Blue's tool calls and actions, or
 * Red's attacks and thinking time; under them, the estimated cost of the
 * side's model calls in the round.
 *
 * They render when one of them changes, never on a text delta.
 */
export function AgentStats({
  roundId,
  side,
  limits = UNKNOWN_LIMITS,
}: AgentStatsProps) {
  const usage = useLive(selectAgentUsage(roundId, side));
  const allowed = useLive(selectAllowedToolCalls(roundId, side));
  const refused = useLive(selectRefusedToolCalls(roundId, side));
  const actions = useLive((state) =>
    countActions(selectToolCalls(roundId, side)(state)),
  );
  const attacks = useLive((state) => {
    const attackedAt = selectAttackedAt(roundId)(state);
    const stage = attackStage(
      roundId !== null,
      selectPhase(roundId)(state),
      attackedAt !== null,
    );
    return attackedAt !== null || stage === "masked" ? 1 : 0;
  });

  // Every value of a round is known, if only as zero: nothing reported.
  const known = usage !== null;
  const calls = allowed + refused;

  return (
    <dl className={styles.stats}>
      <Stat
        label={t.stats.input}
        title={
          usage === null
            ? undefined
            : t.stats.inputDetail(
                formatCount(usage.inputTokens),
                formatCount(usage.cacheCreationInputTokens),
                formatCount(usage.cacheReadInputTokens),
              )
        }
      >
        {usage === null ? null : formatCount(totalInputTokens(usage))}
      </Stat>
      <Stat label={t.stats.output}>
        {usage === null ? null : formatCount(usage.outputTokens)}
      </Stat>
      {side === "blue" ? (
        <>
          <Stat label={t.stats.toolCalls}>
            {known ? (
              <>
                {quota(calls, limits.calls)}
                {refused > 0 && (
                  <span className={styles.extra}>
                    {" "}
                    · {t.stats.refused(refused)}
                  </span>
                )}
              </>
            ) : null}
          </Stat>
          <Stat label={t.stats.actions}>
            {known ? quota(actions, limits.actions) : null}
          </Stat>
        </>
      ) : (
        <>
          <Stat label={t.stats.attacks}>
            {known ? formatCount(attacks) : null}
          </Stat>
          <Stat label={t.stats.thinking}>
            {usage === null ? null : formatDuration(usage.durationMs)}
          </Stat>
        </>
      )}
      <Cost roundId={roundId} side={side} />
    </dl>
  );
}
