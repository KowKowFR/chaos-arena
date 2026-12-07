import { messages } from "../../../i18n/index.ts";
import type { Side } from "../../../types/index.ts";
import { BlockPlaceholder } from "../BlockPlaceholder.tsx";
import { SideScore } from "../scoreboard/SideScore.tsx";

const t = messages.live.agents;

/**
 * Card of one agent (design/DESIGN.md §6.4, item 2).
 *
 * PLACEHOLDER until the card is built (issue #82): replace the body of this
 * component, keep its name and its `side` prop.
 *
 * The big score is done: keep `<SideScore side={side} />` where the mockup
 * puts it, at the right of the card header, above the model id. It is the
 * scoreboard of the screen, and it updates by itself.
 */
export function AgentCard({ side }: { side: Side }) {
  return (
    <BlockPlaceholder title={t.title[side]} aside={<SideScore side={side} />} />
  );
}
