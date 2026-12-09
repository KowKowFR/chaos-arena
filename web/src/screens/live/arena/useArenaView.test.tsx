import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import {
  attack,
  event,
  opened,
  score,
  text,
  toolCall,
} from "../../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../../live/index.ts";
import { initialLiveState } from "../../../live/store.ts";
import { setTheme } from "../../../theme/theme.ts";
import { useArenaPalette, useArenaView } from "./useArenaView.ts";

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  setTheme("light");
  window.localStorage.clear();
  document.documentElement.style.removeProperty("--re");
  vi.unstubAllGlobals();
});

describe("useArenaView", () => {
  it("rests both sides until the stream is open", () => {
    const { result } = renderHook(() => useArenaView(false));
    receive(
      opened(1),
      event(2, { type: "round.phase", data: { phase: "attack" } }),
    );

    expect(result.current.poses).toEqual({ red: "idle", blue: "idle" });
    expect(result.current.health).toBe("none");

    act(() => FakeEventSource.latest.open());

    expect(result.current.poses.red).toBe("typing");
    expect(result.current.health).toBe("healthy");
  });

  it("takes the sample round as live, whatever the connection", () => {
    const { result } = renderHook(() => useArenaView(true));
    receive(
      opened(1),
      event(2, { type: "round.phase", data: { phase: "attack" } }),
    );

    expect(result.current.poses.red).toBe("typing");
  });

  it("reads the tournament total, the attack and who started", () => {
    const { result } = renderHook(() => useArenaView(true));
    receive(
      opened(1),
      event(2, { type: "round.phase", data: { phase: "in_progress" } }),
      score(3, 20, 558),
    );
    expect(result.current.points).toEqual({ red: 400, blue: 558 });
    expect(result.current.leader).toBe("blue");
    // The fault is active: Blue has not started yet, so it waits.
    expect(result.current.poses.blue).toBe("idle");

    receive(attack(4), toolCall(5, "call-5"));
    expect(result.current.health).toBe("fault");
    expect(result.current.poses.blue).toBe("typing");
  });

  it("returns the same view while nothing it shows changes", () => {
    const { result } = renderHook(() => useArenaView(true));
    receive(opened(1), score(2, 20, 558));
    const first = result.current;

    receive(text(3, "blue", "x"));
    const active = result.current;
    receive(text(4, "blue", "y"));

    expect(active).not.toBe(first);
    expect(result.current).toBe(active);
  });
});

describe("useArenaPalette", () => {
  it("reads the tokens of the page, again when the theme changes", () => {
    document.documentElement.style.setProperty("--re", "#BA162A");
    const { result } = renderHook(() => useArenaPalette());
    const light = result.current;

    expect(light.dark).toBe(false);
    expect(light.tokens["--re"]).toEqual({
      r: 0xba / 255,
      g: 0x16 / 255,
      b: 0x2a / 255,
    });

    act(() => setTheme("dark"));

    expect(result.current).not.toBe(light);
    expect(result.current.dark).toBe(true);
  });
});
