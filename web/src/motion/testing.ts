import { act } from "@testing-library/react";
import { vi } from "vitest";

// Test doubles for what jsdom lacks. Without them the motion hooks see a
// user who accepts motion, on a visible tab, with every block on screen.
// `vi.unstubAllGlobals()` removes the first two; `showPage()` undoes the
// third.

/**
 * Installs a fake `prefers-reduced-motion` the test controls. Every other
 * media query reports no match.
 */
export function fakeReducedMotion(initial: boolean) {
  let reduced = initial;
  const listeners = new Set<() => void>();

  vi.stubGlobal("matchMedia", (query: string) => ({
    media: query,
    get matches() {
      return query.includes("prefers-reduced-motion") && reduced;
    },
    addEventListener: (_type: "change", listener: () => void) => {
      listeners.add(listener);
    },
    removeEventListener: (_type: "change", listener: () => void) => {
      listeners.delete(listener);
    },
  }));

  return {
    /** Simulates the user changing the system setting. */
    change(next: boolean) {
      reduced = next;
      act(() => listeners.forEach((listener) => listener()));
    },
    /** Number of live `change` subscriptions, to check for leaks. */
    get listenerCount() {
      return listeners.size;
    },
  };
}

/**
 * Installs a fake `IntersectionObserver`. Nothing is on screen until the
 * test says so.
 */
export function fakeIntersectionObserver() {
  const observers = new Set<FakeObserver>();

  class FakeObserver {
    readonly elements = new Set<Element>();
    readonly threshold: number;
    private readonly callback: IntersectionObserverCallback;

    constructor(
      callback: IntersectionObserverCallback,
      options: IntersectionObserverInit = {},
    ) {
      this.callback = callback;
      this.threshold =
        typeof options.threshold === "number" ? options.threshold : 0;
      observers.add(this);
    }

    observe(element: Element) {
      this.elements.add(element);
    }

    unobserve(element: Element) {
      this.elements.delete(element);
    }

    disconnect() {
      this.elements.clear();
      observers.delete(this);
    }

    takeRecords() {
      return [];
    }

    notify(element: Element, isIntersecting: boolean) {
      const entry = { target: element, isIntersecting };
      this.callback(
        [entry as IntersectionObserverEntry],
        this as unknown as IntersectionObserver,
      );
    }
  }

  vi.stubGlobal("IntersectionObserver", FakeObserver);

  function scroll(isIntersecting: boolean, only?: Element) {
    act(() => {
      for (const observer of observers) {
        for (const element of observer.elements) {
          if (!only || only === element) {
            observer.notify(element, isIntersecting);
          }
        }
      }
    });
  }

  return {
    /** Scrolls `element` into view, or every observed element. */
    show: (element?: Element) => scroll(true, element),
    /** Scrolls `element` out of view, or every observed element. */
    hide: (element?: Element) => scroll(false, element),
    /** Thresholds the observers were created with. */
    get thresholds() {
      return Array.from(observers, (observer) => observer.threshold);
    },
    /** Number of observers still connected, to check for leaks. */
    get observerCount() {
      return observers.size;
    },
  };
}

function setPageVisibility(state: DocumentVisibilityState) {
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    get: () => state,
  });
  act(() => {
    document.dispatchEvent(new Event("visibilitychange"));
  });
}

/** Simulates the user switching to another tab. */
export function hidePage() {
  setPageVisibility("hidden");
}

/** Simulates the user coming back to the tab. */
export function showPage() {
  setPageVisibility("visible");
}
