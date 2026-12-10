import { SegmentedControl } from "../../ui/SegmentedControl.tsx";
import { useViewMode } from "../live/story/viewMode.ts";
import { ReplayStory } from "./ReplayStory.tsx";
import { timingText } from "../../rules/timing.ts";
import { useMemo } from "react";
import { Link } from "react-router";
import { DefenceAdvice } from "../../fight/DefenceAdvice.tsx";
import { messages } from "../../i18n/index.ts";
import { paths } from "../../routing/paths.ts";
import type { RoundLog } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { replayHeader } from "./header.ts";
import { actorLabel, formatClock } from "./labels.ts";
import { Player } from "./Player.tsx";
import styles from "./RoundReplay.module.css";
import { scoreScale } from "./scores.ts";
import { AnalysisCard, PointsCard } from "./SideCards.tsx";
import { StepCard } from "./StepCard.tsx";
import { TimelineCard } from "./TimelineCard.tsx";
import { readSteps } from "./steps.ts";
import { stepTitle } from "./title.ts";
import { useReplayPlayer } from "./useReplayPlayer.ts";

const t = messages.replay;

interface RoundReplayProps {
  /** The log of the round, as the API layer gives it. */
  log: RoundLog;
}

/**
 * The replay of one round (design/DESIGN.md §6.6): its header, the player,
 * the step on screen and, next to it, the points after that step and the
 * analysis of the round.
 *
 * A round that is still being played is served with Blue's steps only and
 * refreshed by the API layer: the header says so, and the step on screen
 * stays the same when steps are added.
 */
export function RoundReplay({ log }: RoundReplayProps) {
  const steps = useMemo(() => readSteps(log.steps), [log.steps]);
  const keys = useMemo(() => steps.map((step) => step.key), [steps]);
  const titles = useMemo(() => steps.map(stepTitle), [steps]);
  const scale = useMemo(() => scoreScale(steps), [steps]);
  const header = replayHeader(log.summary);
  const player = useReplayPlayer(keys, (index) => {
    const step = steps[index];
    return step === undefined
      ? ""
      : t.player.announce(
          index + 1,
          steps.length,
          formatClock(step.offset_ms),
          actorLabel(step.actor),
          titles[index] ?? "",
        );
  });
  const step = steps[player.index];
  const round = { over: !header.running, winner: log.summary.round?.winner };
  const summary = log.summary;
  const [view, setView] = useViewMode();
  const times = timingText({
    attackMs: summary.attack_ms ?? null,
    defenceMs: summary.defence_ms ?? null,
    limitMs: null,
    winner: summary.round?.winner ?? null,
  });
  const advice =
    header.running || summary.attack === null ? null : (
      <DefenceAdvice
        className={`ca-up ${styles.delay3} ${styles.advice}`}
        input={{
          attack: summary.attack,
          winner: summary.round?.winner ?? null,
          diagnoses: summary.diagnoses.map((diagnosis) => diagnosis.outcome),
          blueActions: log.steps.filter(
            (entry) => entry.type === "tool_call" && entry.call.side === "blue",
          ).length,
          detected: summary.detection_ms !== null,
          effective: summary.attack_effective,
          recoveryMs: summary.recovery_ms,
          parried: summary.outcome === "parried",
        }}
      />
    );

  return (
    <>
      <div className={`ca-up ${styles.delay1} ${styles.header}`}>
        <div>
          <p className={styles.eyebrow}>{header.eyebrow}</p>
          <h1 className={styles.heading}>{header.heading}</h1>
        </div>
        <div className={styles.pills}>
          <span
            className={classNames(
              styles.pill,
              styles.winner,
              styles[header.winner.tone],
            )}
          >
            {header.winner.label}
          </span>
          <span className={classNames(styles.pill, styles.neutral)}>
            {header.fault}
          </span>
        </div>
      </div>

      <div className={`ca-up ${styles.delay1} ${styles.view}`}>
        <SegmentedControl
          label={messages.live.view.label}
          options={[
            { value: "simple", label: messages.live.view.simple },
            { value: "technical", label: messages.live.view.technical },
          ]}
          value={view}
          onChange={setView}
        />
      </div>

      {times !== "" && (
        <p className={`ca-up ${styles.delay1} ${styles.times}`}>{times}</p>
      )}

      {header.running && (
        <p className={`ca-up ${styles.delay1} ${styles.note}`}>
          {t.running.text} <Link to={paths.live}>{t.running.live}</Link>
        </p>
      )}

      {step === undefined ? (
        <>
          <Card
            as="section"
            aria-label={t.player.label}
            className={`ca-up ${styles.delay2} ${styles.player} ${styles.empty}`}
          >
            <p className={styles.emptyText}>
              {header.running
                ? t.player.empty.running
                : t.player.empty.finished}
            </p>
          </Card>
          <div className={`ca-up ${styles.delay3} ${styles.row}`}>
            <AnalysisCard analysis={log.analysis} running={header.running} />
          </div>
          {advice}
        </>
      ) : view === "simple" ? (
        <>
          <ReplayStory
            steps={steps}
            titles={titles}
            className={`ca-up ${styles.delay2}`}
          />
          {advice}
        </>
      ) : (
        <>
          <Player
            steps={steps}
            titles={titles}
            player={player}
            maxDurationMs={log.max_round_duration_ms}
            className={`ca-up ${styles.delay2} ${styles.player}`}
          />
          <div className={`ca-up ${styles.delay3} ${styles.row}`}>
            <StepCard
              step={step}
              title={titles[player.index] ?? ""}
              round={round}
              attack={log.summary.attack}
            />
            <div className={styles.side}>
              <PointsCard
                score={step.score}
                scale={scale}
                players={log.summary.players}
              />
              <AnalysisCard analysis={log.analysis} running={header.running} />
            </div>
          </div>
          <TimelineCard
            steps={steps}
            titles={titles}
            markers={log.markers}
            selected={player.index}
            onSelect={(index) => player.select(index)}
            className={`ca-up ${styles.delay3} ${styles.timeline}`}
          />
          {advice}
        </>
      )}
    </>
  );
}
