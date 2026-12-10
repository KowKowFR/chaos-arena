import { Jargon } from "../ui/Jargon.tsx";
import { Link } from "react-router";
import { paths } from "../routing/paths.ts";
import { useId } from "react";
import { messages } from "../i18n/index.ts";
import { Badge } from "../ui/Badge.tsx";
import { Card } from "../ui/Card.tsx";
import { defenceAdvice, type AdviceInput } from "./advice.ts";
import styles from "./DefenceAdvice.module.css";

const t = messages.fight.advice;

const TONE = { rule: "neutral", mistake: "red", fine: "green" } as const;

interface DefenceAdviceProps {
  input: AdviceInput;
  /** Inside another card: a plain section with a smaller title. */
  plain?: boolean;
  className?: string;
}

/**
 * After a round: what would have countered Red's attack, and why Blue did
 * not do it, a rule of the game told apart from a mistake of the AI.
 */
export function DefenceAdvice({
  input,
  plain = false,
  className,
}: DefenceAdviceProps) {
  const titleId = useId();
  const advice = defenceAdvice(input);
  const Title = plain ? "h3" : "h2";
  const Heading = plain ? "h4" : "h3";
  const body = (
    <>
      <Title id={titleId} className={styles.title}>
        {t.title}
      </Title>
      <div className={styles.columns}>
        <div>
          <Heading className={styles.heading}>{t.counter}</Heading>
          <ul className={styles.list}>
            {advice.counters.map((counter) => (
              <li key={counter}>
                <Jargon text={counter} />
              </li>
            ))}
          </ul>
          <Link to={paths.attacks} className={styles.more}>
            {t.allAttacks}
          </Link>
        </div>
        <div>
          <Heading className={styles.heading}>{t.why}</Heading>
          <ul className={styles.list}>
            {advice.reasons.map((reason) => (
              <li key={reason.text} className={styles.reason}>
                <Badge tone={TONE[reason.kind]}>{t.kinds[reason.kind]}</Badge>
                <span>
                  <Jargon text={reason.text} />
                </span>
              </li>
            ))}
          </ul>
        </div>
      </div>
    </>
  );
  if (plain) {
    return (
      <section
        aria-labelledby={titleId}
        className={`${styles.plain} ${className ?? ""}`}
      >
        {body}
      </section>
    );
  }
  return (
    <Card
      as="section"
      aria-labelledby={titleId}
      className={`${styles.card} ${className ?? ""}`}
    >
      {body}
    </Card>
  );
}
