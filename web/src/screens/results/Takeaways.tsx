import { useId } from "react";
import { Link } from "react-router";
import { messages } from "../../i18n/index.ts";
import { replayPath } from "../../routing/paths.ts";
import type { RoundSummary } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import type { Takeaway } from "./takeaways.ts";
import styles from "./Takeaways.module.css";

const t = messages.results.takeaways;

interface TakeawaysProps {
  takeaways: readonly Takeaway[];
  /** How the takeaways were read from the numbers, in one sentence. */
  rule: string;
  /** The round the call to action replays; none without a lost round. */
  lostRound: RoundSummary | null;
  className?: string;
}

/**
 * Key takeaways (design/DESIGN.md §6.5): facts read from the numbers of the
 * tab (takeaways.ts), each after a dot whose colour says whom it favours,
 * and the replay of a round Blue lost.
 */
export function Takeaways({
  takeaways,
  rule,
  lostRound,
  className,
}: TakeawaysProps) {
  const titleId = useId();

  return (
    <Card
      as="section"
      className={classNames(styles.card, className)}
      aria-labelledby={titleId}
    >
      <h2 id={titleId} className={styles.title}>
        {t.title}
      </h2>
      <p className={styles.rule}>{rule}</p>
      <ul className={styles.list} role="list">
        {takeaways.map(({ tone, text }) => (
          <li key={text} className={styles.item}>
            <span
              className={classNames(styles.dot, styles[tone])}
              aria-hidden="true"
            />
            <span>{text}</span>
          </li>
        ))}
      </ul>
      {lostRound !== null && (
        <Link className={styles.replay} to={replayPath(lostRound.round.id)}>
          {t.replay(lostRound.round.number)}
        </Link>
      )}
    </Card>
  );
}
