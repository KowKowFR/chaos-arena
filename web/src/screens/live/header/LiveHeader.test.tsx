import { act, render, screen } from "@testing-library/react";
import { Profiler, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installFakeEventSource } from "../../../live/fakeEventSource.ts";
import {
  attack,
  clock,
  event,
  opened,
  score,
  slo,
  text,
  toolCall,
  toolResult,
  usage,
} from "../../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../../live/index.ts";
import { initialLiveState } from "../../../live/store.ts";
import { LiveHeader } from "./LiveHeader.tsx";
import { PhaseTimeline } from "./PhaseTimeline.tsx";
import { RoundClock } from "./RoundClock.tsx";

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

/**
 * The same events, all stamped with the second the round was joined at: the
 * fixtures space events one second apart, which alone would move the clock.
 */
function sameSecond(...events: LiveEvent[]): LiveEvent[] {
  return events.map((original) => ({ ...original, at: clock(1) }));
}

/** Renders `ui` and counts the commits that happen inside it. */
function renderCounted(ui: ReactNode) {
  const commits = vi.fn();
  render(
    <Profiler id="counted" onRender={commits}>
      {ui}
    </Profiler>,
  );
  return () => commits.mock.calls.length;
}

beforeEach(() => {
  vi.useFakeTimers();
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("LiveHeader", () => {
  it("does not render for what it does not show", () => {
    const commits = renderCounted(<LiveHeader />);
    receive(opened(1));
    const before = commits();

    // Reasoning of both sides, SLO samples, usage, scores, the attack and
    // Blue's observations, in several batches of the same second.
    receive(
      ...sameSecond(
        text(2, "blue", "The p95 "),
        text(3, "red", "Choice made."),
      ),
    );
    receive(...sameSecond(slo(4, 660), usage(5, "blue"), score(6, 20, 558)));
    receive(
      ...sameSecond(attack(7), toolCall(8, "call-8"), toolResult(9, "call-8")),
    );
    receive(...sameSecond(text(10, "blue", "is above 300 ms.")));

    expect(commits()).toBe(before);
    expect(screen.getByText("Manche 07")).toBeInTheDocument();
  });

  it("renders once per second for the clock, and for nothing else", () => {
    const commits = renderCounted(<LiveHeader />);
    receive(opened(1));
    const before = commits();

    for (let second = 0; second < 3; second += 1) {
      act(() => {
        vi.advanceTimersByTime(1000);
      });
    }

    expect(commits()).toBe(before + 3);
    expect(screen.getByRole("timer")).toHaveTextContent("00:04");
  });
});

describe("PhaseTimeline", () => {
  it("renders when Blue starts repairing, not on each of its calls", () => {
    const declare = event(8, {
      type: "tool.call",
      data: {
        id: "call-8",
        side: "blue",
        tool: "declare",
        args: { service: "tasks", kind: "network_latency" },
        verdict: { status: "allowed" },
      },
    });
    receive(
      opened(1),
      event(2, { type: "round.phase", data: { phase: "in_progress" } }),
    );
    const roundId = liveStore.getState().roundOrder[0];
    const commits = renderCounted(<PhaseTimeline roundId={roundId} />);
    const before = commits();

    // Blue observes: allowed calls, their results, a refused call.
    receive(toolCall(3, "call-3"), toolResult(4, "call-3"));
    receive(toolCall(5, "call-5"), toolCall(6, "call-6", "blue", true));
    expect(commits()).toBe(before);

    receive(toolResult(7, "call-5"), declare);
    expect(commits()).toBe(before + 1);
    expect(screen.getByRole("list")).toHaveAccessibleDescription(
      "Phase en cours : Réparation, 4 sur 6.",
    );

    receive(toolCall(9, "call-9"));
    expect(commits()).toBe(before + 1);
  });
});

describe("RoundClock", () => {
  it("reads 'elapsed' while the round time limit is not known", () => {
    receive(opened(1));
    render(<RoundClock roundId={liveStore.getState().roundOrder[0]} />);

    expect(screen.getByRole("timer")).toHaveTextContent("00:01écoulé");
  });

  it("reads 'of 10:00' when it is given the limit", () => {
    receive(opened(1));
    render(
      <RoundClock
        roundId={liveStore.getState().roundOrder[0]}
        limitMs={600_000}
      />,
    );

    expect(screen.getByRole("timer")).toHaveTextContent("00:01sur 10:00");
  });

  it("stops its timer when it leaves the page", () => {
    receive(opened(1));
    const { unmount } = render(
      <RoundClock roundId={liveStore.getState().roundOrder[0]} />,
    );
    expect(vi.getTimerCount()).toBe(1);

    unmount();

    expect(vi.getTimerCount()).toBe(0);
  });
});
