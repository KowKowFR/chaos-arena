import { useId, useMemo } from "react";
import { FightView } from "../../../fight/FightView.tsx";
import { fightBeat } from "../../../fight/story.ts";
import { messages } from "../../../i18n/index.ts";
import {
  selectAttackedAt,
  selectCurrentRoundId,
  selectDiagnoses,
  selectLatestSlo,
  selectPhase,
  selectToolCalls,
  selectWinner,
  useLive,
} from "../../../live/index.ts";
import { Card } from "../../../ui/Card.tsx";
import styles from "./FightCard.module.css";

const t = messages.fight;

/**
 * The round as a fight between two characters (src/fight): Red attacks,
 * Blue takes the blows, looks for the fault and strikes back. Told from the
 * public facts of the stream only.
 */
export function FightCard() {
  const titleId = useId();
  const round = useLive(selectCurrentRoundId);
  const phase = useLive(selectPhase(round));
  const winner = useLive(selectWinner(round));
  const attacked = useLive((state) => selectAttackedAt(round)(state) !== null);
  const slo = useLive(selectLatestSlo(round));
  const blueSteps = useLive(
    (state) => selectToolCalls(round, "blue")(state).length,
  );
  const lastDiagnosis = useLive(
    (state) => selectDiagnoses(round)(state).at(-1)?.graded.outcome ?? null,
  );
  const sample = slo?.sample ?? null;

  const beat = useMemo(
    () =>
      fightBeat({
        round,
        phase,
        winner,
        attacked,
        slo: sample,
        blueSteps,
        lastDiagnosis,
      }),
    [round, phase, winner, attacked, sample, blueSteps, lastDiagnosis],
  );

  return (
    <Card as="section" aria-labelledby={titleId} className={styles.card}>
      <h2 id={titleId} className={styles.title}>
        {t.title}
      </h2>
      <FightView beat={beat} announce />
    </Card>
  );
}
