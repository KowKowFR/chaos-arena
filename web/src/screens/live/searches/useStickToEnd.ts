import { useCallback, useLayoutEffect, useRef, useState } from "react";

/** How close to its end, in pixels, a log still counts as at its end. */
export const END_SLACK_PX = 24;

type Scrollable = Pick<
  HTMLElement,
  "scrollTop" | "clientHeight" | "scrollHeight"
>;

/** Whether `element` shows its end, give or take {@link END_SLACK_PX}. */
export function isAtEnd(element: Scrollable): boolean {
  const below = element.scrollHeight - element.clientHeight - element.scrollTop;
  return below <= END_SLACK_PX;
}

/**
 * Keeps a scrolling log on its newest entry, the way a terminal does.
 *
 * The log follows its end until the reader leaves it: by scrolling up, or by
 * opening something to read (`release`). From then on nothing moves under
 * their eyes, whatever arrives; `away` is true and `unseen` counts what
 * arrived since. Scrolling back to the end, or `jumpToEnd`, resumes.
 *
 * `content` is what the log shows: the hook scrolls when it changes.
 * `total` is the number of entries ever logged, for `unseen`.
 */
export function useStickToEnd<T extends HTMLElement>(
  content: unknown,
  total: number,
) {
  const ref = useRef<T>(null);
  /** `total` when the reader left the end; `null` while the log follows. */
  const [leftAt, setLeftAt] = useState<number | null>(null);
  const latestTotal = useRef(total);

  useLayoutEffect(() => {
    latestTotal.current = total;
  }, [total]);

  useLayoutEffect(() => {
    const element = ref.current;
    if (element !== null && leftAt === null) {
      element.scrollTop = element.scrollHeight;
    }
  }, [content, leftAt]);

  const onScroll = useCallback(() => {
    const element = ref.current;
    if (element !== null) {
      const atEnd = isAtEnd(element);
      setLeftAt((current) => (atEnd ? null : (current ?? latestTotal.current)));
    }
  }, []);

  const release = useCallback(() => {
    setLeftAt((current) => current ?? latestTotal.current);
  }, []);

  const jumpToEnd = useCallback(() => {
    const element = ref.current;
    if (element !== null) {
      element.scrollTop = element.scrollHeight;
      // The button that called this is about to go: keep the focus in the log.
      element.focus();
    }
    setLeftAt(null);
  }, []);

  return {
    ref,
    away: leftAt !== null,
    unseen: leftAt === null ? 0 : Math.max(0, total - leftAt),
    onScroll,
    release,
    jumpToEnd,
  };
}
