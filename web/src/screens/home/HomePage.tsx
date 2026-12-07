import { messages } from "../../i18n/index.ts";
import { ScreenPlaceholder } from "../ScreenPlaceholder.tsx";

/** Home (design/DESIGN.md §6.2). Placeholder until the screen is built. */
export function HomePage() {
  return <ScreenPlaceholder title={messages.home.title} />;
}
