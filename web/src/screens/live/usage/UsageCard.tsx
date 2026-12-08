import { useId, useState } from "react";
import { messages } from "../../../i18n/index.ts";
import {
  selectAgentUsage,
  selectCurrentRoundId,
  selectIsIncomplete,
  selectPhase,
  useLive,
  type LiveState,
} from "../../../live/index.ts";
import type { Side } from "../../../types/index.ts";
import { Badge } from "../../../ui/Badge.tsx";
import { Card } from "../../../ui/Card.tsx";
import { SideChip } from "../../../ui/SideChip.tsx";
import { SAMPLE_TOURNAMENT } from "../demo/sampleRound.ts";
import {
  SAMPLE_CREDITS,
  createTournamentUsageSelector,
  creditsUsedPercent,
  formatCount,
  formatUsd,
  formatUsdShort,
  tokenSplit,
  totalTokens,
  type MonthlyCredits,
} from "./usage.ts";
import styles from "./UsageCard.module.css";

const t = messages.live.usage;

const SIDES: readonly Side[] = ["red", "blue"];

/** Whether the store holds the sample match of `/live?demo=1`. */
const selectIsSample = (state: LiveState) =>
  state.tournament.id === SAMPLE_TOURNAMENT;

interface UsageCardProps {
  /**
   * The monthly API credits: the `budget` of `GET /api/usage`, as served.
   * The live stream says nothing about them and the screen does not read
   * the API yet, so it passes nothing and the card says the credits are not
   * available: an amount is never shown as if it were known.
   */
  credits?: MonthlyCredits | null;
}

/**
 * Claude usage card (design/DESIGN.md §6.4, item 6): the tokens of the round
 * split between Red and Blue, the monthly API credits, and three mini stats.
 *
 * Everything but the credits is added up from the `llm.usage` events of the
 * live stream (`usage.ts`):
 * - tokens are input, output, cache writes and cache reads, as the
 *   `total_tokens` of the read API;
 * - costs are the agents' own estimates and say so;
 * - the tournament is the total of the tournament only while the store
 *   holds every round of it; otherwise the tile is named after the rounds
 *   it adds up.
 *
 * With `/live?demo=1` the card shows the sample round, the credits of the
 * mockup included, under the amber "Sample data" badge.
 */
export function UsageCard({ credits = null }: UsageCardProps) {
  const titleId = useId();
  const connection = useLive();
  const isSample = useLive(selectIsSample);
  const roundId = useLive(selectCurrentRoundId);
  const red = useLive(selectAgentUsage(roundId, "red"));
  const blue = useLive(selectAgentUsage(roundId, "blue"));
  const incomplete = useLive(selectIsIncomplete(roundId));
  const over = useLive(selectPhase(roundId)) === "finished";
  const [selectTournament] = useState(createTournamentUsageSelector);
  const tournament = useLive(selectTournament);

  const hasRound = roundId !== null;
  const usage = { red, blue };
  const split = tokenSplit(totalTokens(red), totalTokens(blue));
  const calls = (red?.calls ?? 0) + (blue?.calls ?? 0);
  const roundCost = (red?.costMicroUsd ?? 0) + (blue?.costMicroUsd ?? 0);
  // The sample match is played in the browser: the state of the connection
  // to the referee says nothing about it.
  const stale = hasRound && !over && !isSample && connection === "reconnecting";

  // The month of the mockup, plus what the sample rounds on screen cost.
  const month =
    credits ??
    (isSample
      ? {
          ...SAMPLE_CREDITS,
          used_micro_usd:
            SAMPLE_CREDITS.used_micro_usd + tournament.costMicroUsd,
        }
      : null);
  const monthPercent = month === null ? null : creditsUsedPercent(month);

  return (
    <Card as="section" className={styles.card} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        {isSample && <Badge tone="amber">{t.sample}</Badge>}
      </div>
      <p className={styles.subtitle}>{t.subtitle}</p>

      <div className={styles.body}>
        <div>
          <p className={styles.row}>
            <span>{t.tokens.label}</span>
            <span className={`tabular-nums ${styles.figure}`}>
              {hasRound ? formatCount(split.total) : t.tokens.none}
            </span>
          </p>
          <div className={styles.track} aria-hidden="true">
            <span
              className={styles.red}
              style={{ width: `${split.redWidth}%` }}
            />
            <span
              className={styles.blue}
              style={{ width: `${split.blueWidth}%` }}
            />
          </div>
          {!hasRound && <p className={styles.shares}>{t.tokens.noRound}</p>}
          {hasRound && calls === 0 && (
            <p className={styles.shares}>{t.tokens.empty}</p>
          )}
          {hasRound && calls > 0 && (
            <ul className={`tabular-nums ${styles.shares}`} role="list">
              {SIDES.map((side) => {
                const percent =
                  side === "red" ? split.redPercent : split.bluePercent;
                return (
                  <li key={side} className={styles.share}>
                    <SideChip side={side} />
                    {(usage[side]?.calls ?? 0) === 0 || percent === null
                      ? t.tokens.noCall(t.sides[side])
                      : t.tokens.share(t.sides[side], percent)}
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        <div>
          <p className={styles.row}>
            <span>{t.credits.label}</span>
            {month === null ? (
              <span className={styles.missing}>{t.credits.unavailable}</span>
            ) : (
              <span className={`tabular-nums ${styles.figure}`}>
                {month.included_micro_usd === null
                  ? t.credits.used(formatUsd(month.used_micro_usd))
                  : t.credits.of(
                      formatUsd(month.used_micro_usd),
                      formatUsdShort(month.included_micro_usd),
                    )}
              </span>
            )}
          </p>
          {monthPercent !== null && (
            <div className={styles.track} aria-hidden="true">
              <span
                className={styles.credits}
                style={{ width: `${monthPercent}%` }}
              />
            </div>
          )}
          {month === null && (
            <p className={styles.hint}>{t.credits.unavailableHint}</p>
          )}
          {month !== null && monthPercent === null && (
            <p className={styles.hint}>{t.credits.noAllowance}</p>
          )}
        </div>

        <dl className={styles.stats}>
          <div className={styles.stat}>
            <dt>{t.stats.round}</dt>
            <dd className="tabular-nums">
              {hasRound ? formatUsd(roundCost) : t.stats.none}
            </dd>
          </div>
          <div className={styles.stat}>
            <dt>
              {tournament.complete || tournament.rounds === 0
                ? t.stats.tournament
                : t.stats.roundsSeen(tournament.rounds)}
            </dt>
            <dd className="tabular-nums">
              {hasRound ? formatUsd(tournament.costMicroUsd) : t.stats.none}
            </dd>
          </div>
          <div className={styles.stat}>
            <dt>{t.stats.calls}</dt>
            <dd className="tabular-nums">
              {hasRound ? formatCount(calls) : t.stats.none}
            </dd>
          </div>
        </dl>
      </div>

      <div className={styles.notes}>
        <p>
          <Badge tone="amber" className={styles.estimate}>
            {t.estimate}
          </Badge>
          {t.notes.definitions}
        </p>
        {hasRound && !tournament.complete && (
          <p>{t.notes.partialTournament(tournament.rounds)}</p>
        )}
        {incomplete && <p>{t.notes.incompleteRound}</p>}
        {stale && <p>{t.notes.stale}</p>}
      </div>
    </Card>
  );
}
