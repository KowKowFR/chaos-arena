import { useId, useState, type CSSProperties } from "react";
import { messages } from "../../../i18n/index.ts";
import {
  selectAttackedAt,
  selectCurrentRoundId,
  selectDiagnoses,
  selectFinishedAt,
  selectOpenedAt,
  selectPhases,
  selectSlo,
  useLive,
  type LiveState,
  type PhaseEntry,
} from "../../../live/index.ts";
import { useMotionGate } from "../../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../../motion/usePrefersReducedMotion.ts";
import type { DiagnosisOutcome } from "../../../types/index.ts";
import { Card } from "../../../ui/Card.tsx";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { parseTime } from "../clock/roundClock.ts";
import { SAMPLE_TOURNAMENT } from "../demo/sampleRound.ts";
import styles from "./LatencyChart.module.css";
import {
  GRID_MS,
  HEIGHT,
  WIDTH,
  formatLatency,
  horizonFor,
  latencyY,
  timeX,
} from "./scale.ts";
import {
  clockTime,
  describeChart,
  latencyText,
  markerSentence,
  roundMarkers,
  trendOf,
  type Marker,
} from "./summary.ts";
import { extendTrace, samplesUntil, traceArea, type Trace } from "./trace.ts";

const t = messages.live.latency;

const VIEW_BOX = `0 0 ${WIDTH} ${HEIGHT}`;

/** Where the glyph of a marker sits on its line, from the top of the frame. */
const GLYPH_Y = 9;

type GlyphKind = "attack" | DiagnosisOutcome;

/** The mark inside the ring of a diagnosis: a check, a dash or a cross. */
const GRADE_MARKS: Record<DiagnosisOutcome, string> = {
  correct: "M-3 0.2 L-1 2.4 L3 -2.2",
  partial: "M-3 0 H3",
  wrong: "M-2.3 -2.3 L2.3 2.3 M2.3 -2.3 L-2.3 2.3",
};

const GLYPH_KINDS: readonly GlyphKind[] = [
  "attack",
  "correct",
  "partial",
  "wrong",
];

/**
 * The shape that tells the markers apart without their color: a triangle
 * for the attack, a ring for a diagnosis with its grade drawn inside.
 * Centered on the origin; shared by the chart and its legend.
 */
function MarkerGlyph({ kind }: { kind: GlyphKind }) {
  if (kind === "attack") {
    return <path className={styles.glyphSolid} d="M-5 -4.5 H5 L0 4.5 Z" />;
  }
  return (
    <>
      <circle className={styles.glyphRing} r="6.5" />
      <path className={styles.glyphMark} d={GRADE_MARKS[kind]} />
    </>
  );
}

const glyphOf = (marker: Marker): GlyphKind =>
  marker.kind === "attack" ? "attack" : marker.outcome;

/** Whether the store holds the sample match of `/live?demo=1`. */
const selectIsSample = (state: LiveState) =>
  state.tournament.id === SAMPLE_TOURNAMENT;

/**
 * When the round stopped: its `finished_at`, or the time it entered
 * `finished` when the event carried none. `null` while it is played.
 */
function endOf(
  finishedAt: string | null,
  phases: readonly PhaseEntry[],
): number | null {
  if (finishedAt !== null) {
    return parseTime(finishedAt);
  }
  const last = phases.at(-1);
  return last?.phase === "finished" ? parseTime(last.at) : null;
}

interface LatencyChartProps {
  /**
   * The SLO threshold on the p95 of the gateway, in milliseconds: the amber
   * dashed line of the mockup and "threshold 300 ms" next to the latest
   * value. Neither the stream nor the read API says what it is yet (it is in
   * the referee's SLO rules), so the screen passes nothing and no line is
   * drawn: a threshold the referee may not apply is not shown.
   */
  thresholdMs?: number;
}

/**
 * Latency chart (design/DESIGN.md §6.4, item 5): the p95 of the gateway
 * over the round, with the attack and the diagnoses marked on it.
 *
 * AXES (`scale.ts`). Latency is logarithmic over a fixed 1 ms to 10 s, time
 * is the round clock from zero over a horizon that grows in steps. A sample
 * placed once stays where it is until the horizon steps.
 *
 * EXTENSION (design/DESIGN.md §5, line drawing). Each `slo.sample` appends
 * one segment to the paths (`trace.ts`) and renders this component once.
 * The motion is then the browser's: the line and its area are revealed by a
 * clip whose edge travels to the new sample, and the head dot travels with
 * it, both linearly over the time between the last two samples. Nothing is
 * rendered per frame. A batch of several samples, a change of horizon, the
 * first drawing, reduced motion and a chart out of sight show the picture
 * at once instead.
 *
 * TEXT ALTERNATIVE (`summary.ts`). The chart is described by a paragraph
 * that follows the stream without being announced; only a new marker (the
 * attack, a diagnosis) is announced, politely.
 */
export function LatencyChart({ thresholdMs }: LatencyChartProps) {
  const titleId = useId();
  const summaryId = useId();
  const reducedMotion = usePrefersReducedMotion();
  // Off screen or in a hidden tab, a new sample is shown without a glide.
  const { observe, running } = useMotionGate<HTMLDivElement>();
  const connection = useLive();
  const isSample = useLive(selectIsSample);
  const roundId = useLive(selectCurrentRoundId);
  const openedAt = useLive(selectOpenedAt(roundId));
  const finishedAt = useLive(selectFinishedAt(roundId));
  const phases = useLive(selectPhases(roundId));
  const attackedAt = useLive(selectAttackedAt(roundId));
  const diagnoses = useLive(selectDiagnoses(roundId));
  const series = useLive(selectSlo(roundId));

  const hasRound = roundId !== null;
  const untilMs = endOf(finishedAt, phases);
  const over = untilMs !== null;
  const points = samplesUntil(series, untilMs);

  // The round clock starts when the round opened. A round joined after its
  // opening has no start: time is then counted from its first sample.
  const openedMs = parseTime(openedAt);
  const firstMs = points[0]?.t ?? Number.NaN;
  const originMs = openedMs ?? (Number.isFinite(firstMs) ? firstMs : null);
  const markers =
    originMs === null ? [] : roundMarkers(originMs, attackedAt, diagnoses);
  const horizonMs = horizonFor(
    originMs === null
      ? 0
      : Math.max(
          0,
          (points.at(-1)?.t ?? originMs) - originMs,
          (untilMs ?? originMs) - originMs,
          markers.at(-1)?.elapsedMs ?? 0,
        ),
  );

  // The paths are kept from one sample to the next and only extended.
  const [kept, keep] = useState<Trace | null>(null);
  const trace =
    originMs === null
      ? null
      : extendTrace(kept, points, { originMs, horizonMs });
  if (trace !== kept) {
    keep(trace);
  }

  const latest = points.at(-1);
  const latestMs = latest?.sample.gateway_latency_p95_ms ?? null;
  const trend = trendOf(points);
  // The sample match is played in the browser: the state of the connection
  // to the referee says nothing about it.
  const stale = hasRound && !over && !isSample && connection === "reconnecting";
  const summary = describeChart({
    hasRound,
    originMs,
    points,
    markers,
    over,
    stale,
    thresholdMs,
  });
  const lastMarker = markers.at(-1);

  let note: string | null = null;
  if (!hasRound) {
    note = t.empty.noRound;
  } else if (points.length === 0) {
    note = t.empty.noSample;
  }

  const tip = trace?.tip ?? null;
  const head = trace?.head ?? null;
  const motion = {
    "--reveal": `${tip === null ? 0 : Number(((tip.x / WIDTH) * 100).toFixed(3))}%`,
    "--head-x": `${Number((head?.x ?? 0).toFixed(1))}px`,
    "--head-y": `${Number((head?.y ?? 0).toFixed(1))}px`,
    "--tick": `${reducedMotion || !running ? 0 : (trace?.glideMs ?? 0)}ms`,
  } as CSSProperties;

  return (
    <Card as="section" className={styles.card} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        <p className={styles.now}>
          {stale && <span>{t.stale}</span>}
          {thresholdMs !== undefined && latestMs !== null && (
            <span
              className={classNames(
                styles.level,
                latestMs > thresholdMs ? styles.above : styles.within,
              )}
              aria-hidden="true"
            />
          )}
          <span className={`tabular-nums ${styles.value}`}>
            {latestMs !== null && latencyText(latestMs)}
            {latestMs === null && latest !== undefined && t.noValue}
            {latest === undefined && <span aria-hidden="true">{t.none}</span>}
          </span>
          {trend !== null && <span>{t.trends[trend.direction]}</span>}
          {thresholdMs !== undefined && (
            <span>{t.threshold(formatLatency(thresholdMs))}</span>
          )}
        </p>
      </div>

      <div className={styles.chart}>
        <div className={styles.scale} aria-hidden="true">
          {GRID_MS.map((latencyMs) => (
            <span
              key={latencyMs}
              className={styles.tick}
              style={{ top: `${(latencyY(latencyMs) / HEIGHT) * 100}%` }}
            >
              {t.axis.latency[latencyMs]}
            </span>
          ))}
        </div>

        <div className={styles.plot} style={motion} ref={observe}>
          <svg className={styles.layer} viewBox={VIEW_BOX} aria-hidden="true">
            {GRID_MS.map((latencyMs) => (
              <line
                key={latencyMs}
                className={styles.grid}
                x1="0"
                x2={WIDTH}
                y1={latencyY(latencyMs)}
                y2={latencyY(latencyMs)}
              />
            ))}
            {thresholdMs !== undefined && (
              <line
                className={styles.threshold}
                x1="0"
                x2={WIDTH}
                y1={latencyY(thresholdMs)}
                y2={latencyY(thresholdMs)}
              />
            )}
          </svg>

          {/* The series, revealed up to the head by the clip of `.series`. */}
          <svg
            className={classNames(styles.layer, styles.series)}
            viewBox={VIEW_BOX}
            aria-hidden="true"
          >
            {trace !== null && trace.line !== "" && (
              <>
                <path className={styles.area} d={traceArea(trace)} />
                <path className={styles.line} d={trace.line} />
              </>
            )}
          </svg>

          <svg
            className={styles.layer}
            viewBox={VIEW_BOX}
            role="img"
            aria-label={t.chart}
            aria-describedby={summaryId}
          >
            {markers.map((marker) => (
              <g
                key={marker.key}
                className={styles[glyphOf(marker)]}
                transform={`translate(${Number(timeX(marker.elapsedMs, horizonMs).toFixed(1))} 0)`}
              >
                <line className={styles.markerLine} y1="0" y2={HEIGHT} />
                <g transform={`translate(0 ${GLYPH_Y})`}>
                  <MarkerGlyph kind={glyphOf(marker)} />
                </g>
              </g>
            ))}
            {head !== null && (
              <g className={styles.head}>
                <circle className={styles.halo} r="9" />
                <circle className={styles.dot} r="4.5" />
              </g>
            )}
          </svg>

          {note !== null && (
            <p className={styles.note} aria-hidden="true">
              {note}
            </p>
          )}
        </div>

        <div className={`tabular-nums ${styles.time}`} aria-hidden="true">
          <span>
            {hasRound && openedMs === null ? t.axis.firstSample : clockTime(0)}
          </span>
          <span>{t.axis.time}</span>
          <span>{clockTime(horizonMs)}</span>
        </div>
      </div>

      <ul
        className={styles.legend}
        // `list-style: none` makes some screen readers forget it is a list.
        role="list"
        aria-label={t.legend.label}
      >
        {GLYPH_KINDS.map((kind) => (
          <li key={kind} className={styles.key}>
            <svg
              className={classNames(styles.swatch, styles[kind])}
              viewBox="-8 -8 16 16"
              aria-hidden="true"
            >
              <MarkerGlyph kind={kind} />
            </svg>
            {kind === "attack"
              ? t.legend.attack
              : t.legend.diagnosis(t.outcomes[kind])}
          </li>
        ))}
        {thresholdMs !== undefined && (
          <li className={styles.key}>
            <span className={styles.thresholdKey} aria-hidden="true" />
            {t.legend.threshold}
          </li>
        )}
      </ul>

      <VisuallyHidden as="p" id={summaryId}>
        {summary}
      </VisuallyHidden>
      {/* Announced when a marker appears, never for a sample. */}
      <div aria-live="polite">
        <VisuallyHidden>
          {lastMarker === undefined ? "" : markerSentence(lastMarker)}
        </VisuallyHidden>
      </div>
    </Card>
  );
}
