import { useEffect } from "react";
import { useLocation } from "react-router";
import { messages } from "../../i18n/index.ts";
import { SegmentedControl } from "../../ui/SegmentedControl.tsx";
import { RoundStory } from "./story/RoundStory.tsx";
import { useViewMode } from "./story/viewMode.ts";
/*
 * Live screen (design/DESIGN.md §6.4).
 *
 * LAYOUT. Five rows, 16 px apart. From 1280 px up, rows 2 to 4 hold two
 * blocks; below, every block takes the full width, in this order:
 *
 *   row 1  header                                      header/
 *   row 2  the 3D fight        | Claude usage card     fight/, usage/
 *   row 3  Red agent card      | Blue agent card       agents/, activity/
 *   row 4  latency chart       | service traffic map   latency/, traffic/
 *   row 5  rounds strip and Red's answer sheet         rounds/
 *
 * The fight comes first: what a newcomer understands at a glance (Red
 * attacks, Blue defends, src/fight). The agent cards hold the detail: each holds the activity timeline of
 * its side, every step with its command, reason, verdict, result, points
 * and cost (#200). Row 2 is two equal columns; rows 3 and 4 are a wide
 * block and a 380 px side block. The grid is in LivePage.module.css and
 * nothing in a block depends on it: the root element of a block is its
 * card, which fills the cell it is given.
 *
 * A BLOCK. Each block is a component in its own folder whose root element
 * is a `<Card as="section">` labelled by its title (an `h2`). Its strings
 * are in the sub-section of `live` named after the folder in
 * src/i18n/en.ts. It reads the stream with `useLive(selector)` from
 * src/live, subscribed to the narrowest selector: the header does not
 * render on a text delta. Test it in the real shell with
 * `renderApp("/live")`, feeding the store with `ingest(liveStore, events)`
 * (see LivePage.test.tsx).
 *
 * Shared by the blocks, to import and not to copy:
 *   - scoreboard/SideScore.tsx: the big score of a side. The agent card
 *     keeps it at the right of its header.
 *   - clock/useRoundClock.ts with `formatClock` (clock/roundClock.ts): the
 *     round clock, for anything that shows the time of the round.
 *   - header/phaseTimeline.ts: `repairStarted`, the Detection/Repair rule.
 *
 * SAMPLE ROUND. The referee has no live endpoint yet, so the store is empty
 * on a developer's machine. `/live?demo=1` plays a sample round into the
 * store (demo/), with every type of event, under a "Sample data" badge.
 */
import { useSearchParams } from "react-router";
import { AgentCard } from "./agents/AgentCard.tsx";
import { useSampleMatch } from "./demo/useSampleMatch.ts";
import { FightCard } from "./fight/FightCard.tsx";
import { useLatestTournament } from "./header/latestTournament.ts";
import { LiveHeader } from "./header/LiveHeader.tsx";
import { LatencyChart } from "./latency/LatencyChart.tsx";
import styles from "./LivePage.module.css";
import { RoundsStrip } from "./rounds/RoundsStrip.tsx";
import { TrafficMap } from "./traffic/TrafficMap.tsx";
import { UsageCard } from "./usage/UsageCard.tsx";

/** Query parameter that turns the sample round on: `/live?demo=1`. */
const DEMO_PARAM = "demo";

/** Live (design/DESIGN.md §6.4): a round between two agents, as it happens. */
export function LivePage() {
  const [searchParams] = useSearchParams();
  const sample = searchParams.get(DEMO_PARAM) === "1";
  useSampleMatch(sample);
  const tournament = useLatestTournament();
  const [view, setView] = useViewMode();
  const { hash } = useLocation();

  // A « Détails » link of the simple view opens the technical view on its
  // step: scroll to it once it is drawn.
  useEffect(() => {
    if (view === "technical" && hash.startsWith("#step-")) {
      document.getElementById(hash.slice(1))?.scrollIntoView();
    }
  }, [view, hash]);

  return (
    <div className={styles.page}>
      <LiveHeader sample={sample} tournament={tournament} />

      <div className={styles.view}>
        <SegmentedControl
          label={messages.live.view.label}
          options={[
            { value: "simple", label: messages.live.view.simple },
            { value: "technical", label: messages.live.view.technical },
          ]}
          value={view}
          onChange={setView}
        />
        <span className={styles.viewHint}>{messages.live.view.hint}</span>
      </div>

      {view === "simple" ? (
        <>
          <div className={`ca-up ${styles.delay1} ${styles.split}`}>
            <FightCard tournament={tournament} />
            <RoundStory />
          </div>
          <div className={`ca-up ${styles.delay2}`}>
            <RoundsStrip />
          </div>
        </>
      ) : (
        <>
          <div className={`ca-up ${styles.delay1} ${styles.split}`}>
            <FightCard tournament={tournament} />
            <UsageCard />
          </div>

          <div className={`ca-up ${styles.delay2} ${styles.pair}`}>
            <AgentCard side="red" tournament={tournament} />
            <AgentCard side="blue" tournament={tournament} />
          </div>

          <div className={`ca-up ${styles.delay3} ${styles.split}`}>
            <LatencyChart />
            <TrafficMap />
          </div>

          <div className={`ca-up ${styles.delay3}`}>
            <RoundsStrip />
          </div>
        </>
      )}
    </div>
  );
}
