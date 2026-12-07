import { act, render, renderHook, screen } from "@testing-library/react";
import { StrictMode, useRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { samples } from "../types/generated/samples.ts";
import type { Side } from "../types/index.ts";
import { FLUSH_INTERVAL_MS, RETRY_MAX_MS } from "./connection.ts";
import { FakeEventSource, installFakeEventSource } from "./fakeEventSource.ts";
import {
  ROUND_7,
  ROUND_8,
  attack,
  finished,
  opened,
  score,
  slo,
  text,
} from "./fixtures.ts";
import {
  selectAgentText,
  selectCurrentRoundId,
  selectRevealedAttack,
  selectRoundScore,
  selectSlo,
  selectTournamentScore,
} from "./selectors.ts";
import { initialLiveState, liveStore } from "./store.ts";
import { reconnectLive, useLive } from "./useLive.ts";

function source(): FakeEventSource {
  return FakeEventSource.latest;
}

/** Lets the batch that is waiting reach the store, and React render it. */
function flush(): void {
  act(() => {
    vi.advanceTimersByTime(FLUSH_INTERVAL_MS);
  });
}

/** Shows the reasoning of one side and counts how often it rendered. */
function Reasoning({ side }: { side: Side }) {
  const renders = useRef(0);
  const roundId = useLive(selectCurrentRoundId);
  const reasoning = useLive(selectAgentText(roundId, side));
  // eslint-disable-next-line react-hooks/refs -- a render counter, for the test
  renders.current += 1;
  return (
    // eslint-disable-next-line react-hooks/refs -- a render counter, for the test
    <p data-testid={side} data-renders={renders.current}>
      {reasoning}
    </p>
  );
}

function renders(side: Side): number {
  return Number(screen.getByTestId(side).dataset.renders);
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

describe("useLive", () => {
  it("opens the stream on mount and returns the connection status", () => {
    const { result } = renderHook(() => useLive());

    expect(FakeEventSource.instances).toHaveLength(1);
    expect(source().url).toBe("/api/live");
    expect(result.current).toBe("connecting");

    act(() => source().open());
    expect(result.current).toBe("open");

    act(() => source().drop());
    expect(result.current).toBe("reconnecting");

    act(() => {
      vi.advanceTimersByTime(RETRY_MAX_MS);
      source().open();
    });
    expect(result.current).toBe("open");
  });

  it("returns what a selector reads, once the batch is applied", () => {
    const { result } = renderHook(() => useLive(selectTournamentScore));
    act(() => source().open());

    act(() => {
      source().send(opened(1));
      source().send(score(2, 20, 500));
    });
    expect(result.current).toBeNull();

    flush();
    expect(result.current).toEqual({ red: 400, blue: 500 });
  });

  it("carries the generated samples from the wire to a component", () => {
    const sampleRound = samples.RoundId[0];
    const { result } = renderHook(() => ({
      roundId: useLive(selectCurrentRoundId),
      text: useLive(selectAgentText(sampleRound, "blue")),
      score: useLive(selectRoundScore(sampleRound)),
      slo: useLive(selectSlo(sampleRound)),
      attack: useLive(selectRevealedAttack(sampleRound)),
    }));
    act(() => source().open());

    act(() => {
      for (const sample of samples.Event) {
        source().send(sample);
      }
    });
    flush();

    expect(result.current.roundId).toBe(sampleRound);
    expect(result.current.text).toBe(samples.AgentText[0].text);
    expect(result.current.score).toEqual({ red: 135, blue: -10 });
    expect(result.current.slo).toHaveLength(1);
    expect(result.current.attack).toEqual(samples.Attack[0]);
  });

  it("masks Red's attack until the round is finished", () => {
    const { result } = renderHook(() =>
      useLive(selectRevealedAttack(useLive(selectCurrentRoundId))),
    );
    act(() => source().open());

    act(() => {
      source().send(opened(1));
      source().send(attack(2));
      source().send(text(3, "red", "Choice made."));
    });
    flush();
    expect(result.current).toBeNull();

    act(() => source().send(finished(4)));
    flush();
    expect(result.current).toMatchObject({
      kind: "network_latency",
      target: "notifier",
    });
  });

  it("renders a component only for what it reads", () => {
    render(
      <>
        <Reasoning side="blue" />
        <Reasoning side="red" />
      </>,
    );
    act(() => source().open());
    act(() => {
      source().send(opened(1));
      source().send(text(2, "blue", "The p95 "));
      source().send(text(3, "red", "Choice made."));
    });
    flush();
    const blueBefore = renders("blue");
    const redBefore = renders("red");

    act(() => {
      source().send(text(4, "blue", "is above "));
      source().send(slo(5, 660));
      source().send(score(6, 20, 500));
      source().send(text(7, "blue", "300 ms."));
    });
    flush();

    expect(screen.getByTestId("blue")).toHaveTextContent(
      "The p95 is above 300 ms.",
    );
    // Two deltas in one batch: one render. Nothing for the other side.
    expect(renders("blue")).toBe(blueBefore + 1);
    expect(renders("red")).toBe(redBefore);
  });

  it("shares one connection between every component that uses it", () => {
    const first = renderHook(() => useLive());
    const second = renderHook(() => useLive(selectCurrentRoundId));
    render(<Reasoning side="blue" />);

    expect(FakeEventSource.instances).toHaveLength(1);

    first.unmount();
    second.unmount();

    expect(source().closed).toBe(false);
  });

  it("closes the stream and its timers when the last user unmounts", () => {
    const { unmount } = renderHook(() => useLive());
    act(() => {
      source().open();
      source().ping();
      source().send(opened(1));
    });

    unmount();

    expect(source().closed).toBe(true);
    expect(liveStore.getState().connection.status).toBe("closed");
    expect(liveStore.getState().lastSeq).toBe(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("stops retrying when it unmounts while the referee is away", () => {
    const { unmount } = renderHook(() => useLive());
    act(() => source().failWithHttpError());

    unmount();
    vi.advanceTimersByTime(10 * RETRY_MAX_MS);

    expect(FakeEventSource.instances).toHaveLength(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("keeps a single open connection under StrictMode", () => {
    renderHook(() => useLive(), { wrapper: StrictMode });

    const open = FakeEventSource.instances.filter(
      (instance) => !instance.closed,
    );
    expect(open).toHaveLength(1);
    expect(liveStore.getState().connection.status).toBe("connecting");
  });

  it("survives a referee restart without remounting anything", () => {
    render(<Reasoning side="blue" />);
    const { result: status } = renderHook(() => useLive());
    act(() => {
      source().open();
      source().send(opened(1));
      source().send(text(2, "blue", "The p95 is above 300 ms. "));
    });
    flush();
    const paragraph = screen.getByTestId("blue");

    act(() => source().drop());
    for (let attempt = 0; attempt < 4; attempt += 1) {
      act(() => {
        vi.advanceTimersByTime(RETRY_MAX_MS);
        source().failWithHttpError();
      });
    }
    expect(status.current).toBe("reconnecting");
    expect(paragraph).toHaveTextContent("The p95 is above 300 ms.");

    act(() => {
      vi.advanceTimersByTime(RETRY_MAX_MS);
    });
    expect(source().url).toBe("/api/live?after=2");
    act(() => {
      source().open();
      source().send(text(3, "blue", "Which service is slow?"));
      source().send(opened(4, ROUND_8, 8));
    });
    flush();

    expect(status.current).toBe("open");
    expect(screen.getByTestId("blue")).toBe(paragraph);
    // The component follows the stream into the next round.
    expect(paragraph).toHaveTextContent("");
    expect(liveStore.getState().rounds[ROUND_7].agents.blue.text).toBe(
      "The p95 is above 300 ms. Which service is slow?",
    );
  });
});

describe("reconnectLive", () => {
  it("replaces the connection of the mounted hook right away", () => {
    const { result } = renderHook(() => useLive());
    act(() => source().failWithHttpError());
    expect(result.current).toBe("reconnecting");

    act(() => reconnectLive());

    expect(FakeEventSource.instances).toHaveLength(2);
    expect(result.current).toBe("connecting");
  });

  it("does nothing when no component uses the stream", () => {
    reconnectLive();

    expect(FakeEventSource.instances).toHaveLength(0);
  });
});
