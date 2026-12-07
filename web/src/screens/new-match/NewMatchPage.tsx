import { messages } from "../../i18n/index.ts";
import { ScreenPlaceholder } from "../ScreenPlaceholder.tsx";

/** New match (design/DESIGN.md §6.3). Placeholder until the screen is built. */
export function NewMatchPage() {
  return <ScreenPlaceholder title={messages.newMatch.title} />;
}
