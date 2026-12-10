import { useEffect, useState } from "react";
import {
  DEMO_STEP_MS,
  demoBeat,
  demoBody,
  demoCallouts,
} from "../../fight/demo.ts";
import { FightView } from "../../fight/FightView.tsx";
import { messages } from "../../i18n/index.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import styles from "./FightDemo.module.css";
import { SampleBadge } from "./SampleBadge.tsx";
import shared from "./shared.module.css";

const t = messages.fight;

/**
 * A demonstration fight under the three steps of the Home page: Red and
 * Blue act out a scripted round, one sport after the other. Under reduced
 * motion it stays on Red's first hit.
 */
export function FightDemo() {
  const reducedMotion = usePrefersReducedMotion();
  const [step, setStep] = useState(0);
  const [onScreen, setOnScreen] = useState(false);

  // The story moves on only while the fight is on screen in a visible tab.
  useEffect(() => {
    if (reducedMotion || !onScreen) {
      return;
    }
    const timer = window.setInterval(
      () => setStep((current) => current + 1),
      DEMO_STEP_MS,
    );
    return () => window.clearInterval(timer);
  }, [reducedMotion, onScreen]);

  const shown = reducedMotion ? 2 : step;

  return (
    <section
      className={`${shared.container} ${styles.section}`}
      aria-label={t.demo}
    >
      <div className={styles.badge}>
        <SampleBadge />
      </div>
      <FightView
        beat={demoBeat(shown)}
        callouts={demoCallouts(shown)}
        body={demoBody(shown)}
        onRunningChange={setOnScreen}
      />
    </section>
  );
}
