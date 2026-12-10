/**
 * The automated accessibility check (WCAG 2.1 AA): axe-core on every
 * screen, in its main states, rendered in the real shell. What axe cannot
 * see in jsdom is checked elsewhere: contrast on the tokens
 * (src/styles/contrast.test.ts), reduced motion in src/motion and the
 * styles tests, live regions in the tests of each block.
 */
import { act, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import indexHtml from "../index.html?raw";
import { answer, fakeApi, sampleAnswers } from "./api/fakeApi.ts";
import {
  FakeEventSource,
  installFakeEventSource,
} from "./live/fakeEventSource.ts";
import {
  attack,
  event,
  finished,
  opened,
  pricedUsage,
  text,
} from "./live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "./live/index.ts";
import { initialLiveState } from "./live/store.ts";
import { replayPath, resultsPath } from "./routing/paths.ts";
import { LOST } from "./screens/replay/fixtures.ts";
import { SAMPLE_AI } from "./screens/results/fixtures.ts";
import { accessibilityViolations } from "./test/axe.ts";
import { renderApp } from "./test/renderApp.tsx";
import type { Side, ToolVerdict } from "./types/index.ts";

const OPEN = { timeout: 5_000 };

async function page(name: string) {
  await screen.findByRole("heading", { level: 1, name }, OPEN);
  await act(async () => {});
}

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

function call(
  seq: number,
  side: Side,
  tool: string,
  args: Record<string, string | number> = {},
  verdict: ToolVerdict = { status: "allowed" },
): LiveEvent {
  return event(seq, {
    type: "tool.call",
    data: { id: `call-${seq}`, side, tool, args, verdict },
  });
}

function result(seq: number, callSeq: number, output: string): LiveEvent {
  return event(seq, {
    type: "tool.result",
    data: {
      call_id: `call-${callSeq}`,
      output,
      is_error: false,
      diagnosis: null,
    },
  });
}

/** A round with every kind of step on both sides. */
function playRound(): void {
  const diagnosis = { service: "tasks", kind: "network_latency" } as const;
  receive(
    opened(1),
    text(2, "red", "Looking first."),
    pricedUsage(3, "red", 9_000),
    call(4, "red", "pods"),
    result(5, 4, "5/5 Running"),
    attack(6),
    text(7, "blue", "The p95 is high. Which service?"),
    pricedUsage(8, "blue", 12_000),
    call(9, "blue", "promql", { query: "up" }),
    result(10, 9, "line\n".repeat(30)),
    call(
      11,
      "blue",
      "scale",
      { service: "tasks", replicas: 40 },
      {
        status: "refused",
        reason: "out_of_bounds",
        message: "replicas must be between 1 and 5",
      },
    ),
    call(12, "blue", "declare", diagnosis),
    event(13, {
      type: "tool.result",
      data: {
        call_id: "call-12",
        output: "partial",
        is_error: false,
        diagnosis: {
          diagnosis,
          outcome: "partial",
          attempt: 1,
          attempts_left: 2,
        },
      },
    }),
    text(14, "blue", "Partial. Looking again."),
  );
}

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

describe("the document", () => {
  it("names its language and has a title", () => {
    expect(indexHtml).toMatch(/<html lang="fr"/);
    expect(indexHtml).toMatch(/<title>[^<]+<\/title>/);
  });
});

describe("accessibility of every screen (axe, WCAG 2.1 AA)", () => {
  it("Accueil", async () => {
    renderApp("/");
    await screen.findByRole("heading", { level: 1 }, OPEN);
    await act(async () => {});

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Charte", async () => {
    renderApp("/brand");
    await screen.findByRole("heading", { level: 1 }, OPEN);

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Nouveau match", async () => {
    renderApp("/new-match", { api: fakeApi(sampleAnswers()) });
    await page("Nouveau match");
    await screen.findAllByRole("radio", {}, OPEN);

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Live, before anything is received", async () => {
    renderApp("/live");
    await page("En direct");

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Live, while a round is played", async () => {
    renderApp("/live");
    await page("En direct");
    act(() => FakeEventSource.latest.open());
    playRound();

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Live, when the round is over and Red is revealed", async () => {
    renderApp("/live");
    await page("En direct");
    act(() => FakeEventSource.latest.open());
    playRound();
    receive(finished(20));

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Live, the sample round", async () => {
    renderApp("/live?demo=1");
    await page("En direct");
    await screen.findByText("Manche 07", {}, OPEN);

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Résultats", async () => {
    renderApp(resultsPath(SAMPLE_AI), { api: fakeApi(sampleAnswers()) });
    await page("Résultats");
    await screen.findByRole("tablist", {}, OPEN);

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Results, when the referee cannot be reached", async () => {
    renderApp(resultsPath(SAMPLE_AI), {
      api: fakeApi({ ...sampleAnswers(), results: answer.unreachable() }),
    });
    await page("Résultats");
    await screen.findByRole("button", { name: /réessayer/i }, OPEN);

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Replay", async () => {
    renderApp(`${replayPath(LOST.summary.round.id)}?vue=technique`, {
      api: fakeApi({ log: answer.json(LOST) }),
    });
    await screen.findByRole("region", { name: "Lecture de la manche" }, OPEN);

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Replay, simple view", async () => {
    renderApp(replayPath(LOST.summary.round.id), {
      api: fakeApi({ log: answer.json(LOST) }),
    });
    await screen.findByRole(
      "region",
      { name: "La manche en mots simples" },
      OPEN,
    );

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Consommation", async () => {
    renderApp("/usage", { api: fakeApi(sampleAnswers()) });
    await page("Consommation");
    await screen.findByText("Tokens consommés", {}, OPEN);

    expect(await accessibilityViolations()).toEqual([]);
  });

  it("Introuvable", async () => {
    renderApp("/no-such-screen");
    await screen.findByRole("heading", { level: 1 }, OPEN);

    expect(await accessibilityViolations()).toEqual([]);
  });
});
