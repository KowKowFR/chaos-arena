import { Link } from "react-router";
import { messages } from "../../i18n/index.ts";
import { AnimatedMark } from "../../motion/AnimatedMark.tsx";
import { AnimatedText } from "../../motion/AnimatedText.tsx";
import { useMotionGate } from "../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import { useCycle } from "../../motion/useTicker.ts";
import { useTypedText } from "../../motion/useTypedText.ts";
import { paths } from "../../routing/paths.ts";
import styles from "./Hero.module.css";
import { SampleBadge } from "./SampleBadge.tsx";
import shared from "./shared.module.css";
import { useSampleMatch } from "./useSampleMatch.ts";

const t = messages.home.hero;

/** A new verb every 3 s (design/DESIGN.md §6.2). */
const VERB_PERIOD_MS = 3000;

/**
 * Live score banner: a pill linking to Live, with the round and both
 * scores. The values are sample data for now, hence the badge next to it.
 */
function LiveScoreBanner({ running }: { running: boolean }) {
  const match = useSampleMatch(running);

  return (
    <div className={`ca-up ${styles.liveRow}`}>
      <Link to={paths.live} className={styles.pill}>
        <span className={styles.liveBadge}>
          <span className={`ca-live ${styles.liveDot}`} aria-hidden="true" />
          {t.live}
        </span>{" "}
        {t.round} {match.round} · {t.blue}{" "}
        <span className={styles.score}>{match.blueScore}</span> – {t.red}{" "}
        <span className={styles.score}>{match.redScore}</span>
      </Link>
      <SampleBadge />
    </div>
  );
}

/** The verb of the title, typed letter by letter, a new one every 3 s. */
function RotatingVerb({ running }: { running: boolean }) {
  const reducedMotion = usePrefersReducedMotion();
  const animate = running && !reducedMotion;
  const verb = t.verbs[useCycle(t.verbs.length, VERB_PERIOD_MS, animate)];
  const typed = useTypedText(verb, {
    running: animate,
    instant: reducedMotion,
  });

  return (
    // A screen reader hears the first verb, not each typed letter.
    <AnimatedText label={t.verbs[0]} className={styles.verb}>
      {typed}
      <span className={`ca-caret ${styles.caret}`}>|</span>
    </AnimatedText>
  );
}

/**
 * Hero of the Home page (design/DESIGN.md §6.2): animated mark, live score
 * banner linking to Live, the title with its typed, rotating verb, the
 * subtitle, which says the goal in plain words, and three calls to action:
 * start a match, watch it live, see who wins.
 */
export function Hero() {
  const { observe, running, state } = useMotionGate<HTMLElement>();

  return (
    <section
      ref={observe}
      data-motion={state}
      className={`${shared.container} ${styles.hero}`}
    >
      <div className={`ca-up ${styles.mark}`}>
        <AnimatedMark size={96} label={t.logoLabel} />
      </div>

      <LiveScoreBanner running={running} />

      <h1 className={`ca-up ${styles.title}`}>
        {t.titleLead} <br />
        <span className={styles.titleNext}>{t.titleNext}</span>{" "}
        <RotatingVerb running={running} />
      </h1>

      <p className={`ca-up ${styles.subtitle}`}>{t.subtitle}</p>

      <div className={`ca-up ${styles.actions}`}>
        <Link
          to={paths.newMatch}
          className={`${shared.button} ${shared.primary}`}
        >
          {t.setUpMatch}
        </Link>
        <Link
          to={paths.live}
          className={`${shared.button} ${shared.secondary}`}
        >
          {t.watchLive}
        </Link>
        <Link
          to={paths.results}
          className={`${shared.button} ${shared.secondary}`}
        >
          {t.seeStandings}
        </Link>
      </div>
    </section>
  );
}
