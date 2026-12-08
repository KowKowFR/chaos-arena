import { useId } from "react";
import { messages } from "../../../i18n/index.ts";
import {
  selectAllowedToolCalls,
  selectConnectionStatus,
  selectCurrentRoundId,
  selectIsIncomplete,
  selectOpenedAt,
  selectPhase,
  selectRefusedToolCalls,
  selectToolCalls,
  useLive,
  type LiveState,
} from "../../../live/index.ts";
import type { RoundId } from "../../../types/index.ts";
import { Card } from "../../../ui/Card.tsx";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { formatClock, parseTime } from "../clock/roundClock.ts";
import { useRoundClock } from "../clock/useRoundClock.ts";
import { SAMPLE_TOURNAMENT } from "../demo/sampleRound.ts";
import styles from "./BlueSearches.module.css";
import { SearchRow } from "./SearchRow.tsx";
import { useAnnouncement } from "./useAnnouncement.ts";
import { useStickToEnd } from "./useStickToEnd.ts";

const t = messages.live.searches;

/**
 * Whether the round is the sample round of `/live?demo=1`, which is played
 * in the browser: the connection to the referee says nothing about it.
 */
const selectIsSample =
  (id: RoundId | null) =>
  (state: LiveState): boolean =>
    id !== null && state.rounds[id]?.tournamentId === SAMPLE_TOURNAMENT;

/**
 * Where the round on screen stands for the terminal:
 * - `none`: the stream has not named a round;
 * - `live`: the round is being played and its events are being received;
 * - `stale`: the round is being played, but the stream is disconnected;
 * - `over`: the round is finished.
 */
type Feed = "none" | "live" | "stale" | "over";

function useFeed(roundId: RoundId | null): Feed {
  const phase = useLive(selectPhase(roundId));
  const connection = useLive(selectConnectionStatus);
  const sample = useLive(selectIsSample(roundId));
  if (roundId === null) {
    return "none";
  }
  if (phase === "finished") {
    return "over";
  }
  return sample || connection === "open" ? "live" : "stale";
}

interface RoundProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
}

/**
 * The last line while the round is played: the round clock and a blinking
 * caret. Apart from the log, so that the log does not render every second.
 */
function CursorLine({ roundId }: RoundProps) {
  const seconds = useRoundClock(roundId);

  return (
    <div className={styles.cursor} aria-hidden="true">
      {seconds !== null && (
        <span className="tabular-nums">{formatClock(seconds)}</span>
      )}
      <span className={`ca-caret ${styles.caret}`} />
    </div>
  );
}

/** The log itself: one line per call, oldest first, and its last line. */
function Terminal({ roundId }: RoundProps) {
  const tools = useLive(selectToolCalls(roundId, "blue"));
  const allowed = useLive(selectAllowedToolCalls(roundId, "blue"));
  const refused = useLive(selectRefusedToolCalls(roundId, "blue"));
  const incomplete = useLive(selectIsIncomplete(roundId));
  const openedAtMs = parseTime(useLive(selectOpenedAt(roundId)));
  const feed = useFeed(roundId);
  const total = allowed + refused;
  const { ref, away, unseen, onScroll, release, jumpToEnd } =
    useStickToEnd<HTMLDivElement>(tools, total);
  const announced = useAnnouncement(tools);

  // The store keeps the latest calls only; its counters stay exact.
  const trimmed = total - tools.length;
  let note: string | null = null;
  if (trimmed > 0) {
    note = t.trimmed(trimmed);
  } else if (incomplete && feed !== "none") {
    note = t.incomplete;
  }

  let empty: string | null = null;
  if (feed === "none") {
    empty = t.empty.noRound;
  } else if (tools.length === 0) {
    empty = feed === "over" ? t.empty.none : t.empty.notYet;
  }

  return (
    <div className={styles.terminal}>
      <div
        ref={ref}
        className={styles.log}
        // A log, but silent: what is said of each change is the sentence of
        // the live region below (announce.ts), not a whole output.
        role="log"
        aria-live="off"
        aria-label={t.log}
        // Focusable, so that it can be scrolled from the keyboard.
        tabIndex={0}
        onScroll={onScroll}
      >
        {note !== null && <p className={styles.note}>{note}</p>}
        {empty !== null && <p className={styles.note}>{empty}</p>}
        {tools.length > 0 && (
          <ol
            className={styles.entries}
            // `list-style: none` makes some screen readers forget it is a list.
            role="list"
          >
            {tools.map((entry) => (
              <SearchRow
                key={entry.seq}
                entry={entry}
                openedAtMs={openedAtMs}
                roundOver={feed === "over"}
                onExpand={release}
              />
            ))}
          </ol>
        )}
        {feed === "live" && <CursorLine roundId={roundId} />}
        {feed === "stale" && <p className={styles.end}>{t.disconnected}</p>}
        {feed === "over" && <p className={styles.end}>{t.roundOver}</p>}
      </div>
      {away && (
        <button type="button" className={styles.jump} onClick={jumpToEnd}>
          {unseen > 0 ? t.jumpWithNew(unseen) : t.jump}
        </button>
      )}
      <div aria-live="polite" aria-atomic="true">
        <VisuallyHidden key={announced.id}>{announced.text}</VisuallyHidden>
      </div>
    </div>
  );
}

/**
 * "via the referee", with the live dot while calls are being received. The
 * mockup adds "read-only": not said here, since Blue's actions (restart,
 * scale, rollback, memory limit) are listed too and change the cluster.
 */
function Source({ roundId }: RoundProps) {
  const live = useFeed(roundId) === "live";

  return (
    <span className={styles.source}>
      {live && <span className={`ca-live ${styles.dot}`} aria-hidden="true" />}
      {t.source}
    </span>
  );
}

/**
 * "Blue's searches, live" (design/DESIGN.md §6.4, item 3): the terminal
 * listing every tool call of Blue in the round on screen, in the order the
 * referee ruled on them, each joined with its result when it arrives.
 *
 * What is printed for a call is in `command.ts` (tag and command) and
 * `searchEntry.ts` (what followed); how the log scrolls in
 * `useStickToEnd.ts`; what a screen reader is told in `announce.ts`.
 *
 * A result line is colored by what the stream states, never by reading the
 * output: red for a call that failed to run and for a wrong diagnosis,
 * amber for a partial one, green for a correct one. Whether a normal output
 * "reveals a problem", as the mockup colors it, is not in the stream.
 *
 * The terminal starts over with each round: it is keyed by the round.
 */
export function BlueSearches() {
  const titleId = useId();
  const roundId = useLive(selectCurrentRoundId);

  return (
    <Card as="section" className={styles.card} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        <Source roundId={roundId} />
      </div>
      <Terminal key={roundId ?? ""} roundId={roundId} />
    </Card>
  );
}
