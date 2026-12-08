import type { ReactNode } from "react";
import { messages } from "../../../i18n/index.ts";
import {
  selectAgentUsage,
  selectAllowedToolCalls,
  selectAttackedAt,
  selectPhase,
  selectRefusedToolCalls,
  selectToolCalls,
  useLive,
} from "../../../live/index.ts";
import type { RoundId, Side } from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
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
        {children === null ? (
          <>
            <span aria-hidden="true">{t.empty}</span>
            <VisuallyHidden>{t.stats.none}</VisuallyHidden>
          </>
        ) : (
          children
        )}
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
 * Red's attacks and thinking time.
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
    </dl>
  );
}
