import { useMemo } from "react";
import {
  selectAgent,
  selectAttackedAt,
  selectCurrentRoundId,
  selectPhase,
  selectTournamentScore,
  selectWinner,
  useLive,
  type LiveState,
} from "../../../live/index.ts";
import type { RoundId, Side } from "../../../types/index.ts";
import { useTheme } from "../../../theme/theme.ts";
import { useIsActive } from "./activity.ts";
import { readPalette, type ArenaPalette } from "./palette.ts";
import { arenaView, type ArenaView } from "./view.ts";

/** Whether anything was received from `side` in the round: text, a model call or a tool call. */
const selectStarted =
  (roundId: RoundId | null, side: Side) => (state: LiveState) => {
    const agent = selectAgent(roundId, side)(state);
    return (
      agent !== null &&
      (agent.text !== "" || agent.usage.calls > 0 || agent.tools.length > 0)
    );
  };

/**
 * What the arena shows (`view.ts`), from the live store. It reads public
 * facts only, each through the narrowest selector: the phase, the winner,
 * whether the attack landed, the tournament total and whether each side is
 * active. It never reads Red's answer sheet, nor any text: the component
 * renders when one of these facts changes, not on every event.
 *
 * `sample`: the sample round plays in the browser (`/live?demo=1`), where
 * the state of the connection to the referee says nothing.
 */
export function useArenaView(sample: boolean): ArenaView {
  const connection = useLive();
  const round = useLive(selectCurrentRoundId);
  const phase = useLive(selectPhase(round));
  const winner = useLive(selectWinner(round));
  const attacked = useLive((state) => selectAttackedAt(round)(state) !== null);
  const points = useLive(selectTournamentScore);
  const redStarted = useLive(selectStarted(round, "red"));
  const blueStarted = useLive(selectStarted(round, "blue"));
  const redActive = useIsActive("red");
  const blueActive = useIsActive("blue");
  const live = sample || connection === "open";

  return useMemo(
    () =>
      arenaView({
        live,
        round,
        phase,
        winner,
        attacked,
        points,
        active: { red: redActive, blue: blueActive },
        started: { red: redStarted, blue: blueStarted },
      }),
    [
      live,
      round,
      phase,
      winner,
      attacked,
      points,
      redActive,
      blueActive,
      redStarted,
      blueStarted,
    ],
  );
}

/**
 * The colors of the design tokens for the scene, read again when the theme
 * changes.
 */
export function useArenaPalette(): ArenaPalette {
  const { theme } = useTheme();
  return useMemo(() => {
    const style = window.getComputedStyle(document.documentElement);
    return readPalette(
      (token) => style.getPropertyValue(token),
      theme === "dark",
    );
  }, [theme]);
}
