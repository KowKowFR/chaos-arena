import { messages } from "../../i18n/index.ts";
import { ScreenPlaceholder } from "../ScreenPlaceholder.tsx";

/** Replay (design/DESIGN.md §6.6). Placeholder until the screen is built. */
export function ReplayPage() {
  return <ScreenPlaceholder title={messages.replay.title} />;
}
