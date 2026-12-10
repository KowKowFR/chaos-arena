import { messages } from "../i18n/index.ts";

const t = messages.guide;

/** The screen of `pathname`, by its first segment: `/results/4` → `results`. */
export function screenOf(pathname: string): keyof typeof t.screens | null {
  const first = pathname.split("/").filter(Boolean)[0] ?? "";
  return Object.hasOwn(t.screens, first)
    ? (first as keyof typeof t.screens)
    : null;
}
