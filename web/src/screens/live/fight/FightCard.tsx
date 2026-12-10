import { slotInRound } from "../../../format/players.ts";
import type { Tournament } from "../../../types/index.ts";
import { useId, useMemo } from "react";
import { callouts, serviceOfArgs } from "../../../fight/callouts.ts";
import { DefenceAdvice } from "../../../fight/DefenceAdvice.tsx";
import { FightView } from "../../../fight/FightView.tsx";
import { fightBeat } from "../../../fight/story.ts";
import { messages } from "../../../i18n/index.ts";
import {
  selectAttackedAt,
  selectCurrentRoundId,
  selectRoundNumber,
  selectRoundTournament,
  selectDiagnoses,
  selectLatestSlo,
  selectPhase,
  selectRevealedAttack,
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
export function FightCard({
  tournament = null,
}: {
  /** The latest tournament, which says which player plays each side. */
  tournament?: Tournament | null;
}) {
  const titleId = useId();
  const round = useLive(selectCurrentRoundId);
  const number = useLive(selectRoundNumber(round));
  const tournamentId = useLive(selectRoundTournament(round));
  const config =
    tournament !== null && tournament.id === tournamentId
      ? tournament.config
      : null;
  const players =
    config === null || number === null
      ? undefined
      : {
          red: messages.live.agents.model.slot(
            slotInRound(config, number, "red"),
          ),
          blue: messages.live.agents.model.slot(
            slotInRound(config, number, "blue"),
          ),
        };
  const phase = useLive(selectPhase(round));
  const winner = useLive(selectWinner(round));
  const attacked = useLive((state) => selectAttackedAt(round)(state) !== null);
  const slo = useLive(selectLatestSlo(round));
  const blueCalls = useLive(selectToolCalls(round, "blue"));
  const diagnoses = useLive(selectDiagnoses(round));
  const revealed = useLive(selectRevealedAttack(round));
  const blueSteps = blueCalls.length;
  const lastDiagnosis = diagnoses.at(-1)?.graded.outcome ?? null;
  const last = blueCalls.at(-1) ?? null;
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

  const bubbles = useMemo(
    () =>
      callouts({
        moment: beat.moment,
        slo: sample,
        lastDiagnosis,
        revealed,
        lastCall:
          last === null
            ? null
            : {
                tool: last.call.tool,
                service: serviceOfArgs(last.call.args),
                refused: last.call.verdict.status === "refused",
              },
      }),
    [beat.moment, sample, lastDiagnosis, revealed, last],
  );

  return (
    <Card as="section" aria-labelledby={titleId} className={styles.card}>
      <h2 id={titleId} className={styles.title}>
        {t.title}
      </h2>
      <FightView
        beat={beat}
        callouts={bubbles}
        players={players}
        defences={config?.defences}
        body={{
          slo: sample,
          lastDiagnosis,
          revealed,
          lastCall:
            last === null
              ? null
              : {
                  tool: last.call.tool,
                  service: serviceOfArgs(last.call.args),
                  refused: last.call.verdict.status === "refused",
                },
        }}
        announce
      />
      {revealed !== null && (
        <DefenceAdvice
          plain
          input={{
            attack: revealed,
            winner,
            diagnoses: diagnoses.map((diagnosis) => diagnosis.graded.outcome),
            blueActions: blueSteps,
            detected: null,
            effective: null,
            recoveryMs: null,
            defences: config?.defences,
          }}
        />
      )}
    </Card>
  );
}
