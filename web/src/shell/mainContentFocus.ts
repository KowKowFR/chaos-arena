/** Id of the main landmark: target of the skip link and of the focus move on navigation. */
export const MAIN_CONTENT_ID = "main-content";

/**
 * Moves keyboard and screen-reader focus to the main landmark. By default the
 * browser also scrolls it into view; pass `preventScroll` when something else
 * owns the scroll position.
 */
export function focusMainContent(options?: FocusOptions): void {
  document.getElementById(MAIN_CONTENT_ID)?.focus(options);
}
