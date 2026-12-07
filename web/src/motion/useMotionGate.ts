import {
  useEffect,
  useState,
  useSyncExternalStore,
  type RefCallback,
} from "react";
import "./motion.css";

function subscribeToVisibility(onChange: () => void): () => void {
  document.addEventListener("visibilitychange", onChange);
  return () => document.removeEventListener("visibilitychange", onChange);
}

function pageIsVisible(): boolean {
  return document.visibilityState !== "hidden";
}

/** Whether the tab is the visible one. */
export function usePageVisible(): boolean {
  return useSyncExternalStore(subscribeToVisibility, pageIsVisible, () => true);
}

/**
 * Whether `element` intersects the viewport. `threshold` is the share of
 * the element that has to be visible (0: a single pixel is enough).
 * Without `IntersectionObserver` the element counts as visible.
 */
export function useInView(element: Element | null, threshold = 0): boolean {
  const [inView, setInView] = useState(
    () => typeof IntersectionObserver === "undefined",
  );

  useEffect(() => {
    if (!element || typeof IntersectionObserver === "undefined") {
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        const latest = entries[entries.length - 1];
        if (latest) {
          setInView(latest.isIntersecting);
        }
      },
      { threshold },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [element, threshold]);

  return inView;
}

export type MotionState = "running" | "paused";

export interface MotionGate<T extends Element> {
  /** Pass as the `ref` of the block that holds the animation. */
  observe: RefCallback<T>;
  /** True while the block is on screen and the tab is visible. */
  running: boolean;
  /** Value of the `data-motion` attribute of the block (see motion.css). */
  state: MotionState;
}

/**
 * Tells a block when it may animate: only while it is on screen and the tab
 * is visible, so nothing burns CPU out of sight.
 *
 * Destructure the result: pass `observe` as the `ref` of the block, drive
 * its JavaScript animations with `running`, and set `data-motion={state}`
 * on the same element to pause the CSS animations inside it as well.
 */
export function useMotionGate<T extends Element>(
  options: { threshold?: number } = {},
): MotionGate<T> {
  const [element, observe] = useState<T | null>(null);
  const inView = useInView(element, options.threshold);
  const pageVisible = usePageVisible();
  const running = inView && pageVisible;

  return { observe, running, state: running ? "running" : "paused" };
}
