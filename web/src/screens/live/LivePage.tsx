import { messages } from "../../i18n/index.ts";
import { ScreenPlaceholder } from "../ScreenPlaceholder.tsx";

/** Live (design/DESIGN.md §6.4). Placeholder until the screen is built. */
export function LivePage() {
  return <ScreenPlaceholder title={messages.live.title} />;
}
