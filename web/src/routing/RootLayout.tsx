import { useEffect, useRef } from "react";
import { Outlet, ScrollRestoration, useMatches } from "react-router";
import { messages } from "../i18n/index.ts";
import { focusMainContent } from "../shell/mainContentFocus.ts";
import { SkipLink } from "../shell/SkipLink.tsx";

/** What a screen route declares in its `handle`. */
export interface ScreenHandle {
  /** Screen name shown in the browser tab, before the product name. */
  title: string;
}

function isScreenHandle(handle: unknown): handle is ScreenHandle {
  return (
    typeof handle === "object" &&
    handle !== null &&
    "title" in handle &&
    typeof handle.title === "string"
  );
}

/**
 * Root of every route. Holds what a full page load gives for free and a
 * client-side navigation does not:
 * - the document title follows the screen;
 * - focus moves to the main content when the screen changes, so keyboard and
 *   screen-reader users land on the new screen instead of staying on the link
 *   they activated;
 * - the scroll position resets on a new screen and is restored on back and
 *   forward.
 * It also renders the skip link, the first focusable element of every page.
 */
export function RootLayout() {
  const matches = useMatches();
  const screen = matches[matches.length - 1];
  const screenId = screen?.id;
  const screenTitle = isScreenHandle(screen?.handle)
    ? screen.handle.title
    : null;

  useEffect(() => {
    document.title = screenTitle
      ? `${screenTitle} · ${messages.app.name}`
      : messages.app.name;
  }, [screenTitle]);

  // Keyed on the route, not on the URL: moving between two rounds of the
  // Replay screen, for instance, keeps focus where the user put it.
  const focusedScreenId = useRef(screenId);
  useEffect(() => {
    if (focusedScreenId.current === screenId) {
      return;
    }
    focusedScreenId.current = screenId;
    // The scroll position belongs to <ScrollRestoration>: top of the page on
    // a new screen, the previous position on back and forward.
    focusMainContent({ preventScroll: true });
  }, [screenId]);

  return (
    <>
      <SkipLink />
      <Outlet />
      <ScrollRestoration />
    </>
  );
}
