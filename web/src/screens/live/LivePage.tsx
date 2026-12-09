/*
 * Live screen (design/DESIGN.md §6.4, design/reference/03-live.dc.html).
 *
 * LAYOUT. Six rows, 14 px apart. From 1280 px up, rows 3 to 5 hold two
 * blocks; below, every block takes the full width, in this order:
 *
 *   row 1  header                                      header/      done
 *   row 2  the 3D arena, across the screen             arena/       #185
 *   row 3  Red agent card      | Blue agent card       agents/      #82
 *   row 4  Blue's searches     | service traffic map   searches/    #83
 *                                                       traffic/     #84
 *   row 5  latency chart       | Claude usage card     latency/     #85
 *                                                       usage/       #85
 *   row 6  rounds strip and Red's answer sheet         rounds/      done
 *
 * Row 3 is two equal columns; rows 4 and 5 are a wide block and a 380 px
 * side block. The grid is in LivePage.module.css and nothing in a block
 * depends on it: the root element of a block is its card, which fills the
 * cell it is given.
 *
 * BUILDING A BLOCK. Each block still to build is one placeholder component
 * in its own folder. To build it:
 *
 *   1. Replace the body of the placeholder file (agents/AgentCard.tsx,
 *      searches/BlueSearches.tsx, traffic/TrafficMap.tsx,
 *      latency/LatencyChart.tsx, usage/UsageCard.tsx). Keep the exported
 *      name and the props. The root element stays the card: a `<Card
 *      as="section">` labelled by its title.
 *   2. Add files in that folder only. This file, LivePage.module.css and the
 *      other folders do not change.
 *   3. Add strings in the sub-section of `live` named after the folder in
 *      src/i18n/en.ts (`agents`, `searches`, `traffic`, `latency`, `usage`).
 *   4. Read the stream with `useLive(selector)` from src/live, starting from
 *      `useLive(selectCurrentRoundId)`. Subscribe each component to the
 *      narrowest selector: the header does not render on a text delta.
 *   5. Test in the real shell with `renderApp("/live")`, feeding the store
 *      with `ingest(liveStore, events)` (see LivePage.test.tsx).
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
import { ArenaCard } from "./arena/ArenaCard.tsx";
import { useSampleMatch } from "./demo/useSampleMatch.ts";
import { useLatestTournament } from "./header/latestTournament.ts";
import { LiveHeader } from "./header/LiveHeader.tsx";
import { LatencyChart } from "./latency/LatencyChart.tsx";
import styles from "./LivePage.module.css";
import { RoundsStrip } from "./rounds/RoundsStrip.tsx";
import { BlueSearches } from "./searches/BlueSearches.tsx";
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

  return (
    <div className={styles.page}>
      <LiveHeader sample={sample} tournament={tournament} />

      <div className={`ca-up ${styles.delay1}`}>
        <ArenaCard />
      </div>

      <div className={`ca-up ${styles.delay1} ${styles.pair}`}>
        <AgentCard side="red" tournament={tournament} />
        <AgentCard side="blue" tournament={tournament} />
      </div>

      <div className={`ca-up ${styles.delay2} ${styles.split}`}>
        <BlueSearches />
        <TrafficMap />
      </div>

      <div className={`ca-up ${styles.delay3} ${styles.split}`}>
        <LatencyChart />
        <UsageCard />
      </div>

      <div className={`ca-up ${styles.delay3}`}>
        <RoundsStrip />
      </div>
    </div>
  );
}
