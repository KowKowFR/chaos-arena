import { act, render, renderHook, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AnimatedMark } from "./AnimatedMark.tsx";
import { AnimatedText } from "./AnimatedText.tsx";
import { createClock, useClock } from "./clock.ts";
import { CountUp } from "./CountUp.tsx";
import { DrawnLine } from "./DrawnLine.tsx";
import { areaPath, linePath } from "./linePath.ts";
import {
  fakeIntersectionObserver,
  fakeReducedMotion,
  hidePage,
  showPage,
} from "./testing.ts";
import { easeOutCubic, useCountUp } from "./useCountUp.ts";
import { useMotionGate } from "./useMotionGate.ts";
import { usePrefersReducedMotion } from "./usePrefersReducedMotion.ts";
import { useCycle, useTicker } from "./useTicker.ts";
import { useTypedText } from "./useTypedText.ts";

const advance = (ms: number) => act(() => vi.advanceTimersByTime(ms));

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  showPage();
});

describe("useTicker", () => {
  it("counts the periods elapsed", () => {
    const { result } = renderHook(() => useTicker(100));

    expect(result.current).toBe(0);
    advance(100);
    expect(result.current).toBe(1);
    advance(250);
    expect(result.current).toBe(3);
  });

  it("holds no timer while paused and resumes from its count", () => {
    const { result, rerender } = renderHook(
      ({ running }) => useTicker(100, running),
      { initialProps: { running: true } },
    );
    advance(300);

    rerender({ running: false });
    expect(vi.getTimerCount()).toBe(0);
    advance(1000);
    expect(result.current).toBe(3);

    rerender({ running: true });
    advance(100);
    expect(result.current).toBe(4);
  });

  it("clears its timer on unmount", () => {
    const { unmount } = renderHook(() => useTicker(100));
    expect(vi.getTimerCount()).toBe(1);

    unmount();

    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("useCycle", () => {
  it("walks through the items and starts over", () => {
    const { result } = renderHook(() => useCycle(3, 1500));

    const seen = [result.current];
    for (let step = 0; step < 4; step += 1) {
      advance(1500);
      seen.push(result.current);
    }

    expect(seen).toEqual([0, 1, 2, 0, 1]);
  });

  it("stays on the first item when it does not run", () => {
    const { result } = renderHook(() => useCycle(3, 1500, false));

    advance(10_000);

    expect(result.current).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("copes with an empty list", () => {
    const { result } = renderHook(() => useCycle(0, 1500));

    advance(1500);

    expect(result.current).toBe(0);
  });
});

describe("createClock and useClock", () => {
  it("ticks only while something listens, and keeps its count", () => {
    const clock = createClock(100);
    expect(vi.getTimerCount()).toBe(0);

    const stop = clock.subscribe(() => {});
    vi.advanceTimersByTime(300);
    expect(clock.getTicks()).toBe(3);

    stop();
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(1000);
    expect(clock.getTicks()).toBe(3);
  });

  it("runs one timer for all its listeners, until the last one leaves", () => {
    const clock = createClock(100);
    const first = vi.fn();
    const second = vi.fn();

    const stopFirst = clock.subscribe(first);
    const stopSecond = clock.subscribe(second);
    expect(vi.getTimerCount()).toBe(1);
    vi.advanceTimersByTime(100);
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).toHaveBeenCalledTimes(1);

    stopFirst();
    vi.advanceTimersByTime(100);
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).toHaveBeenCalledTimes(2);

    stopSecond();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("keeps two components in step, and stops when neither runs", () => {
    const clock = createClock(100);
    const first = renderHook(({ running }) => useClock(clock, running), {
      initialProps: { running: true },
    });
    const second = renderHook(({ running }) => useClock(clock, running), {
      initialProps: { running: false },
    });

    advance(500);
    expect(first.result.current).toBe(5);
    // Not listening: it kept the count it rendered with.
    expect(second.result.current).toBe(0);

    second.rerender({ running: true });
    expect(second.result.current).toBe(5);
    advance(100);
    expect(first.result.current).toBe(6);
    expect(second.result.current).toBe(6);

    first.rerender({ running: false });
    second.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("useTypedText", () => {
  it("reveals two characters every 100 ms, then stops its timer", () => {
    const { result } = renderHook(() => useTypedText("repairs."));

    expect(result.current).toBe("");
    advance(100);
    expect(result.current).toBe("re");
    advance(200);
    expect(result.current).toBe("repair");
    advance(100);
    expect(result.current).toBe("repairs.");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("follows the pace it is given, without overshooting the text", () => {
    const { result } = renderHook(() =>
      useTypedText("holds on.", { charsPerTick: 5, tickMs: 200 }),
    );

    advance(200);
    expect(result.current).toBe("holds");
    advance(200);
    expect(result.current).toBe("holds on.");
  });

  it("starts over when the text changes", () => {
    const { result, rerender } = renderHook(({ text }) => useTypedText(text), {
      initialProps: { text: "repairs." },
    });
    advance(1000);

    rerender({ text: "diagnoses." });

    expect(result.current).toBe("");
    advance(100);
    expect(result.current).toBe("di");
  });

  it("pauses where it is and resumes", () => {
    const { result, rerender } = renderHook(
      ({ running }) => useTypedText("repairs.", { running }),
      { initialProps: { running: true } },
    );
    advance(200);

    rerender({ running: false });
    expect(vi.getTimerCount()).toBe(0);
    advance(1000);
    expect(result.current).toBe("repa");

    rerender({ running: true });
    advance(100);
    expect(result.current).toBe("repair");
  });

  it("shows the whole text at once, with no timer, when instant", () => {
    const { result } = renderHook(() =>
      useTypedText("repairs.", { instant: true }),
    );

    expect(result.current).toBe("repairs.");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("clears its timer on unmount", () => {
    const { unmount } = renderHook(() => useTypedText("repairs."));
    expect(vi.getTimerCount()).toBe(1);

    unmount();

    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("useCountUp", () => {
  it("eases with a cubic ease-out", () => {
    expect(easeOutCubic(0)).toBe(0);
    expect(easeOutCubic(0.5)).toBe(0.875);
    expect(easeOutCubic(1)).toBe(1);
  });

  it("goes from 0 to the target in one second, fast then slow", () => {
    const { result } = renderHook(() => useCountUp(20));
    expect(result.current).toBe(0);

    advance(500);
    // Half of the time, already most of the way.
    expect(result.current).toBeGreaterThan(16);
    expect(result.current).toBeLessThan(19);

    advance(600);
    expect(result.current).toBe(20);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("never goes backwards or past the target", () => {
    const { result } = renderHook(() => useCountUp(8, { durationMs: 400 }));

    let previous = result.current;
    for (let elapsed = 0; elapsed < 600; elapsed += 50) {
      advance(50);
      expect(result.current).toBeGreaterThanOrEqual(previous);
      expect(result.current).toBeLessThanOrEqual(8);
      previous = result.current;
    }
    expect(previous).toBe(8);
  });

  it("counts again from zero when the target changes", () => {
    const { result, rerender } = renderHook(
      ({ target }) => useCountUp(target),
      { initialProps: { target: 20 } },
    );
    advance(1100);
    expect(result.current).toBe(20);

    rerender({ target: 50 });

    expect(result.current).toBe(0);
    advance(1100);
    expect(result.current).toBe(50);
  });

  it("waits while it does not run, then resumes where it was", () => {
    const { result, rerender } = renderHook(
      ({ running }) => useCountUp(20, { running }),
      { initialProps: { running: false } },
    );
    advance(2000);
    expect(result.current).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    rerender({ running: true });
    advance(500);
    const halfway = result.current;
    expect(halfway).toBeGreaterThan(0);

    rerender({ running: false });
    expect(vi.getTimerCount()).toBe(0);
    advance(2000);
    expect(result.current).toBe(halfway);

    rerender({ running: true });
    advance(700);
    expect(result.current).toBe(20);
  });

  it("shows the target at once, with no frame requested, when instant", () => {
    const { result } = renderHook(() => useCountUp(20, { instant: true }));

    expect(result.current).toBe(20);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("cancels its frame on unmount", () => {
    const { unmount } = renderHook(() => useCountUp(20));
    expect(vi.getTimerCount()).toBe(1);

    unmount();

    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("CountUp", () => {
  it("shows whole numbers on screen and the final value to assistive technology", () => {
    const { container } = render(<CountUp value={20} />);
    const onScreen = () =>
      container.querySelector('[aria-hidden="true"]')?.textContent;

    expect(onScreen()).toBe("0");
    advance(500);
    expect(onScreen()).toMatch(/^1[6-9]$/);
    // The stable label holds the target from the first frame.
    expect(screen.getByText("20")).not.toHaveAttribute("aria-hidden");

    advance(600);
    expect(onScreen()).toBe("20");
  });

  it("formats both the running and the final value", () => {
    const { container } = render(
      <CountUp value={1500} instant format={(value) => `${value / 1000} k`} />,
    );

    expect(container).toHaveTextContent("1.5 k1.5 k");
  });
});

describe("AnimatedText", () => {
  it("gives assistive technology the label and hides the moving part", () => {
    render(<AnimatedText label="repairs.">rep</AnimatedText>);

    expect(screen.getByText("repairs.")).not.toHaveAttribute("aria-hidden");
    expect(screen.getByText("rep")).toHaveAttribute("aria-hidden", "true");
  });
});

describe("usePrefersReducedMotion", () => {
  it("is false when the browser cannot tell", () => {
    const { result } = renderHook(() => usePrefersReducedMotion());

    expect(result.current).toBe(false);
  });

  it("follows the system setting, and stops listening on unmount", () => {
    const system = fakeReducedMotion(true);
    const { result, unmount } = renderHook(() => usePrefersReducedMotion());
    expect(result.current).toBe(true);

    system.change(false);
    expect(result.current).toBe(false);

    system.change(true);
    expect(result.current).toBe(true);

    unmount();
    expect(system.listenerCount).toBe(0);
  });
});

function Gated({ threshold }: { threshold?: number }) {
  const { observe, running, state } = useMotionGate<HTMLDivElement>({
    threshold,
  });
  return (
    <div ref={observe} data-motion={state} data-testid="block">
      {running ? "running" : "paused"}
    </div>
  );
}

describe("useMotionGate", () => {
  it("runs when the browser has no IntersectionObserver", () => {
    render(<Gated />);

    expect(screen.getByTestId("block")).toHaveTextContent("running");
    expect(screen.getByTestId("block")).toHaveAttribute(
      "data-motion",
      "running",
    );
  });

  it("runs only while the block is on screen", () => {
    const viewport = fakeIntersectionObserver();
    render(<Gated />);
    const block = screen.getByTestId("block");
    expect(block).toHaveAttribute("data-motion", "paused");

    viewport.show(block);
    expect(block).toHaveAttribute("data-motion", "running");

    viewport.hide(block);
    expect(block).toHaveAttribute("data-motion", "paused");
  });

  it("pauses while the tab is hidden", () => {
    render(<Gated />);
    const block = screen.getByTestId("block");

    hidePage();
    expect(block).toHaveAttribute("data-motion", "paused");

    showPage();
    expect(block).toHaveAttribute("data-motion", "running");
  });

  it("asks for the share of the block it was given", () => {
    const viewport = fakeIntersectionObserver();
    render(<Gated threshold={0.4} />);

    expect(viewport.thresholds).toEqual([0.4]);
  });

  it("disconnects its observer on unmount", () => {
    const viewport = fakeIntersectionObserver();
    const { unmount } = render(<Gated />);
    expect(viewport.observerCount).toBe(1);

    unmount();

    expect(viewport.observerCount).toBe(0);
  });
});

describe("linePath and areaPath", () => {
  const points = [
    { x: 0, y: 150.25 },
    { x: 10, y: 149.4 },
    { x: 20, y: 43 },
  ];

  it("draw a line through the points, to one decimal", () => {
    expect(linePath(points)).toBe("M0 150.3 L10 149.4 L20 43");
  });

  it("close the area on the baseline, under the points only", () => {
    expect(areaPath(points, 190)).toBe(
      "M0 150.3 L10 149.4 L20 43 L20 190 L0 190 Z",
    );
  });

  it("are empty without points", () => {
    expect(linePath([])).toBe("");
    expect(areaPath([], 190)).toBe("");
  });
});

describe("DrawnLine", () => {
  const draw = (points: { x: number; y: number }[], baseline?: number) =>
    render(
      <svg>
        <DrawnLine points={points} baseline={baseline} headMs={100} />
      </svg>,
    ).container;

  it("draws the line, the area under it and the head on the latest point", () => {
    const svg = draw(
      [
        { x: 0, y: 150 },
        { x: 10, y: 40 },
      ],
      190,
    );

    const [area, line] = Array.from(svg.querySelectorAll("path"));
    expect(area).toHaveAttribute("d", "M0 150 L10 40 L10 190 L0 190 Z");
    expect(line).toHaveAttribute("d", "M0 150 L10 40");
    const head = svg.querySelector("g");
    expect(head?.style.transform).toBe("translate(10px, 40px)");
    expect(head?.style.transition).toBe("transform 100ms linear");
  });

  it("draws no area without a baseline, and nothing without points", () => {
    expect(draw([{ x: 0, y: 150 }]).querySelectorAll("path")).toHaveLength(1);
    expect(draw([]).querySelector("svg")).toBeEmptyDOMElement();
  });
});

describe("AnimatedMark", () => {
  it("is an image when it has a label", () => {
    render(<AnimatedMark label="Chaos Arena logo" />);

    const mark = screen.getByRole("img", { name: "Chaos Arena logo" });
    expect(mark).toHaveAttribute("width", "96");
    expect(mark.querySelector(".motion-spin")).not.toBeNull();
    expect(mark.querySelector(".motion-halo")).not.toBeNull();
  });

  it("is hidden from assistive technology without a label", () => {
    const { container } = render(<AnimatedMark size={48} />);

    const mark = container.querySelector("svg");
    expect(mark).toHaveAttribute("aria-hidden", "true");
    expect(mark).toHaveAttribute("width", "48");
  });
});
