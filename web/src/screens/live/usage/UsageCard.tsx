import { messages } from "../../../i18n/index.ts";
import { BlockPlaceholder } from "../BlockPlaceholder.tsx";

/**
 * Claude usage card: tokens of the round, credits of the month, three mini
 * stats (design/DESIGN.md §6.4, item 6).
 *
 * PLACEHOLDER until the card is built (issue #85): replace the body of this
 * component and keep its name.
 */
export function UsageCard() {
  return <BlockPlaceholder title={messages.live.usage.title} />;
}
