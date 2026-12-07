import { messages } from "../../i18n/index.ts";
import { ScreenPlaceholder } from "../ScreenPlaceholder.tsx";

/** Usage (design/DESIGN.md §6.7). Placeholder until the screen is built. */
export function UsagePage() {
  return <ScreenPlaceholder title={messages.usage.title} />;
}
