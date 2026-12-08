import { messages } from "../../../i18n/index.ts";
import { BlockPlaceholder } from "../BlockPlaceholder.tsx";

/**
 * "Blue's searches, live": the terminal listing Blue's tool calls
 * (design/DESIGN.md §6.4, item 3).
 *
 * PLACEHOLDER until the terminal is built (issue #83): replace the body of
 * this component and keep its name.
 */
export function BlueSearches() {
  return <BlockPlaceholder title={messages.live.searches.title} />;
}
