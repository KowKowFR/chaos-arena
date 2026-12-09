import { act, render, screen, within } from "@testing-library/react";
import { Profiler } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import {
  attack,
  clock,
  event,
  finished,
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
import {
  fakeIntersectionObserver,
  fakeReducedMotion,
  hidePage,
  showPage,
} from "../../../motion/testing.ts";
import type { DiagnosisOutcome } from "../../../types/index.ts";
import { playSampleMatch } from "../demo/playSampleMatch.ts";
import { LatencyChart } from "./LatencyChart.tsx";
import styles from "./LatencyChart.module.css";

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

/** A reading of the gateway `second` seconds into the round. */
function sample(seq: number, second: number, p95: number | null): LiveEvent {
  if (p95 !== null) {
    return slo(seq, p95, { at: clock(second) });
  }
  return event(
    seq,
    {
      type: "slo.sample",
      data: {
        gateway_error_rate: null,
        gateway_latency_p95_ms: null,
        service_latency_p95_ms: {},
      },
    },
    { at: clock(second) },
  );
}

/** Blue declares a diagnosis at `second`, graded `outcome`. */
function declared(
  seq: number,
  second: number,
  outcome: DiagnosisOutcome,
  attempt = 1,
): LiveEvent[] {
  const id = `declare-${seq}`;
  return [
    event(
      seq,
      {
        type: "tool.call",
        data: {
          id,
          side: "blue",
          tool: "declare",
          args: { service: "tasks", kind: "network_latency" },
          verdict: { status: "allowed" },
        },
      },
      { at: clock(second) },
    ),
    event(
      seq + 1,
      {
        type: "tool.result",
        data: {
          call_id: id,
          output: outcome,
          is_error: false,
          diagnosis: {
            diagnosis: { service: "tasks", kind: "network_latency" },
            outcome,
            attempt,
            attempts_left: 3 - attempt,
          },
        },
      },
      { at: clock(second) },
    ),
  ];
}

const chart = () =>
  screen.getByRole("img", {
    name: "Latence p95 de la gateway au fil de la manche",
  });
const card = () =>
  within(screen.getByRole("region", { name: "Latence p95 · gateway" }));
const plot = () => document.querySelector(`.${styles.plot}`) as HTMLElement;
const motion = (name: string) => plot().style.getPropertyValue(name);
const line = () => document.querySelector(`.${styles.line}`);
const area = () => document.querySelector(`.${styles.area}`);
const head = () => document.querySelector(`.${styles.head}`);
/** The markers drawn on the chart: their kind and their translation. */
const markers = () =>
  Array.from(chart().querySelectorAll(":scope > g"))
    .filter((group) => group !== head())
    .map((group) => [
      ["attack", "correct", "partial", "wrong"].find((kind) =>
        group.classList.contains(styles[kind]),
      ),
      group.getAttribute("transform"),
    ]);
const announcement = () =>
  document.querySelector("[aria-live='polite']")?.textContent;

beforeEach(() => {
  vi.useFakeTimers();
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  showPage();
});

describe("LatencyChart, before there is anything to draw", () => {
  it("says there is no round, and draws nothing", () => {
    render(<LatencyChart />);

    expect(chart()).toHaveAccessibleDescription("Aucune manche en cours.");
    expect(document.querySelector(`.${styles.note}`)).toHaveTextContent(
      "Aucune manche en cours.",
    );
    expect(line()).toBeNull();
    expect(head()).toBeNull();
    expect(markers()).toEqual([]);
  });

  it("waits for the first sample of a round", () => {
    render(<LatencyChart />);

    receive(opened(1));

    expect(document.querySelector(`.${styles.note}`)).toHaveTextContent(
      "En attente de la première mesure.",
    );
    expect(chart()).toHaveAccessibleDescription(
      "Aucune mesure de latence reçue pour l'instant. Pas encore d'attaque. Pas encore de diagnostic.",
    );
    expect(card().getByText("–")).toBeInTheDocument();
    expect(line()).toBeNull();
  });

  it("starts the time axis at the start of the round, over two minutes", () => {
    render(<LatencyChart />);
    receive(opened(1));

    const axis = document.querySelector(`.${styles.time}`);
    expect(axis).toHaveTextContent("00:00temps de manche02:00");
    expect(axis).toHaveClass("tabular-nums");
  });
});

describe("LatencyChart, while the round is played", () => {
  it("extends the same line with each sample, gliding over the time since the previous one", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 100));

    // First drawing: shown at once. 100 ms is the middle grid line (85).
    const drawn = line();
    expect(drawn).toHaveAttribute("d", "M10.7 85h0");
    expect(motion("--tick")).toBe("0ms");
    expect(motion("--head-x")).toBe("10.7px");
    expect(motion("--head-y")).toBe("85px");

    receive(sample(3, 4, 1000));

    // The new segment is appended to the same element, and the head and the
    // edge of the clip travel to it over the two seconds since the last one.
    expect(line()).toBe(drawn);
    expect(drawn).toHaveAttribute("d", "M10.7 85h0 L21.3 42.5");
    expect(area()).toHaveAttribute(
      "d",
      "M10.7 170 L10.7 85 L21.3 42.5 L21.3 170 Z",
    );
    expect(motion("--tick")).toBe("2000ms");
    expect(motion("--head-x")).toBe("21.3px");
    expect(motion("--head-y")).toBe("42.5px");
    expect(motion("--reveal")).toBe("3.333%");
    expect(head()).not.toBeNull();
  });

  it("shows a batch of several samples at once rather than cutting across them", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 100));

    receive(sample(3, 4, 1000), sample(4, 6, 100));

    expect(line()).toHaveAttribute("d", "M10.7 85h0 L21.3 42.5 L32 85");
    expect(motion("--tick")).toBe("0ms");
  });

  it("leaves a hole where the gateway reported no value, and no head in it", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 100), sample(3, 4, 100));

    receive(sample(4, 6, null));
    expect(head()).toBeNull();
    expect(card().getByText("aucune valeur")).toBeInTheDocument();
    expect(chart()).toHaveAccessibleDescription(
      expect.stringContaining(
        "La dernière mesure n'a pas de valeur : la gateway n'en a remonté aucune. Dernière valeur : 100 ms à 00:04.",
      ),
    );

    receive(sample(5, 8, 1000), sample(6, 10, 1000));
    expect(line()).toHaveAttribute(
      "d",
      "M10.7 85h0 L21.3 85 M42.7 42.5h0 L53.3 42.5",
    );
    expect(head()).not.toBeNull();
  });

  it("shows the latest value with its trend, in tabular figures", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 120), sample(3, 4, 124));

    const value = card().getByText("124 ms");
    expect(value).toHaveClass("tabular-nums");
    expect(card().getByText("stable")).toBeInTheDocument();

    receive(sample(4, 6, 660));
    expect(card().getByText("660 ms")).toBeInTheDocument();
    expect(card().getByText("en hausse")).toBeInTheDocument();
  });

  it("marks the attack and each diagnosis at their time, told apart by shape and grade", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 120));

    // 640 units for 120 s: the attack at 30 s is at a quarter of the width.
    receive(attack(3, { at: clock(30) }));
    receive(...declared(4, 60, "partial"), ...declared(6, 90, "correct", 2));

    expect(markers()).toEqual([
      ["attack", "translate(160 0)"],
      ["partial", "translate(320 0)"],
      ["correct", "translate(480 0)"],
    ]);
    // The grade is drawn inside the ring, not only colored.
    const glyphs = Array.from(
      chart().querySelectorAll(`.${styles.glyphMark}`),
      (mark) => mark.getAttribute("d"),
    );
    expect(new Set(glyphs).size).toBe(2);
    expect(chart().querySelectorAll(`.${styles.glyphSolid}`)).toHaveLength(1);
  });

  it("widens the time axis once the round passes its edge, and places the markers again", () => {
    render(<LatencyChart />);
    receive(opened(1), attack(2, { at: clock(30) }), sample(3, 100, 120));
    expect(markers()).toEqual([["attack", "translate(160 0)"]]);

    receive(sample(4, 122, 120));

    expect(document.querySelector(`.${styles.time}`)?.textContent).toContain(
      "05:00",
    );
    expect(markers()).toEqual([["attack", "translate(64 0)"]]);
    expect(motion("--tick")).toBe("0ms");
  });

  it("describes the chart in words, kept current", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 120), sample(3, 4, 124));
    expect(chart()).toHaveAccessibleDescription(
      "Dernier p95 : 124 ms, stable depuis 2 s. Pas encore d'attaque. Pas encore de diagnostic. Échelle logarithmique de 1 ms à 10 s.",
    );

    receive(attack(4, { at: clock(8) }), sample(5, 10, 660));
    receive(...declared(6, 30, "correct"));

    expect(chart()).toHaveAccessibleDescription(
      "Dernier p95 : 660 ms, en hausse par rapport aux 120 ms d'il y a 8 s. " +
        "Attaque appliquée à 00:08. Diagnostic 1 à 00:30 : correct. " +
        "Échelle logarithmique de 1 ms à 10 s.",
    );
  });

  it("announces the attack and the diagnoses, never a sample", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 120));
    const region = document.querySelector("[aria-live='polite']");
    expect(region).not.toBeNull();
    expect(announcement()).toBe("");

    receive(sample(3, 4, 300), sample(4, 6, 660));
    expect(announcement()).toBe("");

    receive(attack(5, { at: clock(8) }));
    expect(announcement()).toBe("Attaque appliquée à 00:08.");

    receive(sample(6, 10, 640));
    expect(announcement()).toBe("Attaque appliquée à 00:08.");

    receive(...declared(7, 30, "wrong"));
    expect(announcement()).toBe("Diagnostic 1 à 00:30 : faux.");
    // The value next to the title is not a live region either.
    expect(card().getByText("640 ms").closest("[aria-live]")).toBeNull();
  });

  it("renders once per sample, and not for what it does not show", () => {
    const commits = vi.fn();
    render(
      <Profiler id="chart" onRender={commits}>
        <LatencyChart />
      </Profiler>,
    );
    receive(opened(1), sample(2, 2, 120));
    const before = commits.mock.calls.length;

    receive(text(3, "blue", "The p95 "), usage(4, "blue"), score(5, 20, 558));
    receive(toolCall(6, "call-6"), toolResult(7, "call-6"));
    expect(commits.mock.calls.length).toBe(before);

    receive(sample(8, 4, 124));
    expect(commits.mock.calls.length).toBe(before + 1);
  });

  it("says when the connection is lost, and keeps what it received", () => {
    render(<LatencyChart />);
    act(() => FakeEventSource.latest.open());
    receive(opened(1), sample(2, 2, 120));

    act(() => FakeEventSource.latest.drop());

    expect(card().getByText("dernière reçue")).toBeInTheDocument();
    expect(chart()).toHaveAccessibleDescription(
      expect.stringContaining(
        "Pas de connexion à l'arbitre : voici le dernier état reçu.",
      ),
    );
    expect(line()).toHaveAttribute("d", "M10.7 81.6h0");
  });
});

describe("LatencyChart, when the round is over", () => {
  it("stops extending: samples after the end are not drawn", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 120), sample(3, 4, 124));

    receive(finished(5), sample(6, 6, 640), sample(7, 8, 650));

    expect(line()).toHaveAttribute("d", "M10.7 81.6h0 L21.3 81");
    expect(card().getByText("124 ms")).toBeInTheDocument();
    expect(chart()).toHaveAccessibleDescription(
      expect.stringContaining("La manche est terminée."),
    );
  });

  it("starts a new line with the next round", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 120), finished(3));

    receive(
      event(
        4,
        {
          type: "round.opened",
          data: {
            id: "next-round",
            tournament_id: "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
            number: 8,
            phase: "open",
            score: { red: 0, blue: 0 },
            winner: null,
            opened_at: clock(100),
            finished_at: null,
          },
        },
        { roundId: "next-round", at: clock(100) },
      ),
      slo(5, 1000, { roundId: "next-round", at: clock(102) }),
    );

    expect(line()).toHaveAttribute("d", "M10.7 42.5h0");
    expect(markers()).toEqual([]);
  });
});

describe("LatencyChart, motion", () => {
  it("moves at once when the user asks for less motion", () => {
    fakeReducedMotion(true);
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 100));

    receive(sample(3, 4, 1000));

    expect(line()).toHaveAttribute("d", "M10.7 85h0 L21.3 42.5");
    expect(motion("--head-x")).toBe("21.3px");
    expect(motion("--tick")).toBe("0ms");
  });

  it("glides again when the preference is lifted", () => {
    const preference = fakeReducedMotion(true);
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 100));

    preference.change(false);
    receive(sample(3, 4, 1000));

    expect(motion("--tick")).toBe("2000ms");
  });

  it("does not glide out of sight: off screen or in a hidden tab", () => {
    const viewport = fakeIntersectionObserver();
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 100));

    receive(sample(3, 4, 1000));
    expect(motion("--head-x")).toBe("21.3px");
    expect(motion("--tick")).toBe("0ms");

    viewport.show();
    receive(sample(4, 6, 100));
    expect(motion("--tick")).toBe("2000ms");

    hidePage();
    receive(sample(5, 8, 1000));
    expect(motion("--tick")).toBe("0ms");
  });
});

describe("LatencyChart, the SLO threshold", () => {
  it("draws no threshold the stream does not give", () => {
    render(<LatencyChart />);
    receive(opened(1), sample(2, 2, 660));

    expect(document.querySelector(`.${styles.threshold}`)).toBeNull();
    expect(
      screen.getByRole("region", { name: "Latence p95 · gateway" }),
    ).not.toHaveTextContent(/threshold/i);
    expect(chart()).not.toHaveAccessibleDescription(/threshold/i);
  });

  it("draws the amber line, its legend and the comparison when it is given one", () => {
    render(<LatencyChart thresholdMs={300} />);
    receive(opened(1), sample(2, 2, 660));

    const threshold = document.querySelector(`.${styles.threshold}`);
    // 300 ms on the logarithmic axis.
    expect(threshold).toHaveAttribute("y1", expect.stringMatching(/^64\.72/));
    expect(card().getByText("seuil 300 ms")).toBeInTheDocument();
    expect(card().getByText("seuil SLO")).toBeInTheDocument();
    expect(chart()).toHaveAccessibleDescription(
      expect.stringContaining("Au-dessus du seuil SLO de 300 ms."),
    );
  });
});

describe("LatencyChart, the sample round", () => {
  it("draws the round of /live?demo=1 as it is played", () => {
    vi.setSystemTime(Date.UTC(2026, 11, 7, 14, 45, 0));
    render(<LatencyChart />);
    const stop = playSampleMatch(liveStore);

    act(() => {
      vi.advanceTimersByTime(60_000);
    });

    // A sample every 2 s from 0 to 60 s, the attack at 8 s, the partial
    // diagnosis at 30 s and the correct one at 56 s.
    expect(line()?.getAttribute("d")?.split(" L")).toHaveLength(31);
    expect(markers().map(([kind]) => kind)).toEqual([
      "attack",
      "partial",
      "correct",
    ]);
    act(() => stop());
  });
});
