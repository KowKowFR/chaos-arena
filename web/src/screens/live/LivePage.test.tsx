import { act, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../live/fakeEventSource.ts";
import {
  ROUND_7,
  ROUND_8,
  attack,
  clock,
  event,
  finished,
  opened,
  round,
  score,
  slo,
  text,
  toolCall,
  toolResult,
} from "../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../live/index.ts";
import { initialLiveState } from "../../live/store.ts";
import { renderApp } from "../../test/renderApp.tsx";
import type { Phase, RoundId, Side } from "../../types/index.ts";
import timelineStyles from "./header/PhaseTimeline.module.css";
import stripStyles from "./rounds/RoundsStrip.module.css";

/**
 * Opens the screen inside the real shell. The route is loaded with real
 * timers; time is then the test's, before any event is received.
 */
async function openLive(path = "/live") {
  renderApp(path);
  await screen.findByRole("heading", { level: 1, name: "Live" });
  // The heading can be found before the effects of the screen have run:
  // let them open the stream.
  await act(async () => {});
  vi.useFakeTimers();
}

/** The referee accepted the connection. */
function connect(): void {
  act(() => FakeEventSource.latest.open());
}

/** Events reach the store in one batch, as after a flush of the stream. */
function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

function advance(ms: number): void {
  act(() => {
    vi.advanceTimersByTime(ms);
  });
}

function phase(seq: number, name: Phase, at = clock(seq)): LiveEvent {
  return event(seq, { type: "round.phase", data: { phase: name } }, { at });
}

/** A call by Blue to `tool`, allowed by the referee. */
function blueCall(seq: number, tool: string): LiveEvent {
  return event(seq, {
    type: "tool.call",
    data: {
      id: `call-${seq}`,
      side: "blue",
      tool,
      args: {},
      verdict: { status: "allowed" },
    },
  });
}

/** A whole round, received as its last event only. */
function pastRound(
  seq: number,
  id: RoundId,
  number: number,
  winner: Side | null,
): LiveEvent {
  const data = round(id, number, {
    phase: "finished",
    winner,
    finished_at: clock(seq),
  });
  return event(seq, { type: "round.finished", data }, { roundId: id });
}

/** The screen, without the sidebar around it. */
const page = () => within(screen.getByRole("main"));
const status = () => page().getByRole("status");
const timeline = () => screen.getByRole("list", { name: "Round phases" });
/** What each segment of the timeline says, in order. */
const segments = () =>
  within(timeline())
    .getAllByRole("listitem")
    .map((item) => item.textContent);
const currentSegment = () =>
  within(timeline())
    .getAllByRole("listitem")
    .filter((item) => item.getAttribute("aria-current") === "step");
const roundClock = () => screen.getByRole("timer", { name: "Round clock" });
const strip = () => screen.getByRole("region", { name: /^Rounds/ });
const cells = () =>
  within(strip())
    .getAllByRole("listitem")
    .map((item) => item.textContent);
const card = (name: string) => within(screen.getByRole("region", { name }));

/** The 3D arena, alone in the row above the agent cards. */
const ARENA = "Arena · the rack takes the leader's color";

const BLOCKS = [
  "Red · attack",
  "Blue · defence",
  "Blue's searches, live",
  "Service traffic map",
  "p95 latency · gateway",
  "Claude usage",
];

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("LivePage, before anything is received", () => {
  it("says it is connecting and shows an empty round, not sample numbers", async () => {
    await openLive();

    expect(status()).toHaveTextContent(
      "Connecting…Opening the stream of the referee.",
    );
    expect(screen.getByText("No round yet")).toBeInTheDocument();
    expect(roundClock()).toHaveTextContent("--:--");
    expect(roundClock()).toHaveTextContent("not started");
    expect(timeline()).toHaveAccessibleDescription("No round in progress.");
    expect(segments()).toEqual([
      "Calm, not reached yet",
      "Attack, not reached yet",
      "Detection, not reached yet",
      "Repair, not reached yet",
      "Back to green, not reached yet",
      "Reveal, not reached yet",
    ]);
    expect(currentSegment()).toHaveLength(0);
    expect(within(strip()).getByText("No round played yet.")).toBeVisible();
    expect(within(strip()).queryByRole("listitem")).not.toBeInTheDocument();
    expect(screen.queryByText("Red's answer sheet")).not.toBeInTheDocument();
    expect(card("Red · attack").getByText("no score yet")).toBeInTheDocument();
    expect(
      card("Blue · defence").getByText("no score yet"),
    ).toBeInTheDocument();
    // Nothing of the mockup's sample round.
    const content = screen.getByRole("main").textContent;
    for (const sample of ["Round 07", "538", "412", "/ 20", "of 10:00"]) {
      expect(content).not.toContain(sample);
    }
    expect(page().queryByText("Sample data")).not.toBeInTheDocument();
  });

  it("waits for a round once connected", async () => {
    await openLive();

    connect();

    expect(status()).toHaveTextContent(
      "WaitingConnected. No round has been opened yet.",
    );
    expect(screen.getByText("No round yet")).toBeInTheDocument();
  });

  it("says so when the referee cannot be reached", async () => {
    await openLive();

    act(() => FakeEventSource.latest.failWithHttpError());

    expect(status()).toHaveTextContent(
      /^Reconnecting…No connection to the referee\. Retrying\.$/,
    );
    expect(roundClock()).toHaveTextContent("--:--");
  });

  it("names the screen with a single heading", async () => {
    await openLive();

    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
  });
});

describe("LivePage, while a round is played", () => {
  it("shows the round and the live badge with its dot", async () => {
    await openLive();
    connect();

    receive(opened(1));

    expect(screen.getByText("Round 07")).toBeInTheDocument();
    expect(status()).toHaveTextContent(/^Live$/);
    expect(status().querySelector(".ca-live")).toHaveAttribute(
      "aria-hidden",
      "true",
    );
  });

  it("moves the timeline through the phases as their events arrive", async () => {
    await openLive();
    connect();

    receive(opened(1));
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Calm, 1 of 6.",
    );
    expect(segments()[0]).toBe("Calm, current phase");
    expect(currentSegment()).toHaveLength(1);
    expect(currentSegment()[0]).toHaveClass(timelineStyles.current);

    receive(phase(2, "attack"));
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Attack, 2 of 6.",
    );
    expect(segments().slice(0, 3)).toEqual([
      "Calm, done",
      "Attack, current phase",
      "Detection, not reached yet",
    ]);
    expect(within(timeline()).getAllByRole("listitem")[0]).toHaveClass(
      timelineStyles.done,
    );

    receive(attack(3), phase(4, "in_progress"));
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Detection, 3 of 6.",
    );

    receive(phase(20, "recovering"));
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Back to green, 5 of 6.",
    );
    expect(segments()[3]).toBe("Repair, done");

    receive(finished(30));
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Reveal, 6 of 6.",
    );
    expect(segments()).toEqual([
      "Calm, done",
      "Attack, done",
      "Detection, done",
      "Repair, done",
      "Back to green, done",
      "Reveal, current phase",
    ]);
  });

  it("stays on Detection while Blue observes and moves to Repair when it acts", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"), phase(3, "in_progress"));

    receive(toolCall(4, "call-4"), toolResult(5, "call-4"));
    receive(blueCall(6, "promql"), toolCall(7, "call-7", "blue", true));
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Detection, 3 of 6.",
    );

    receive(blueCall(8, "restart"));
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Repair, 4 of 6.",
    );
    expect(segments().slice(2, 5)).toEqual([
      "Detection, done",
      "Repair, current phase",
      "Back to green, not reached yet",
    ]);
  });

  it("moves to Repair on Blue's first declaration too", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"), phase(3, "in_progress"));

    receive(blueCall(4, "declare"));

    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Repair, 4 of 6.",
    );
  });

  it("runs the clock from the events and on its own between them", async () => {
    await openLive();
    connect();

    // Received one second after the round opened.
    receive(opened(1));
    expect(roundClock()).toHaveTextContent("00:01elapsed");

    advance(4000);
    expect(roundClock()).toHaveTextContent("00:05");

    // Events that are on time change nothing.
    receive(text(2, "blue", "The p95 "), slo(3, 660, { at: clock(5) }));
    expect(roundClock()).toHaveTextContent("00:05");

    // The phase changed 8 s into the round: the clock follows the referee.
    receive(phase(4, "attack", clock(8)));
    expect(roundClock()).toHaveTextContent("00:08");

    advance(60_000);
    expect(roundClock()).toHaveTextContent("01:08");
  });

  it("shows the tournament total of each side in its card, as it changes", async () => {
    await openLive();
    connect();

    receive(opened(1), score(2, 20, 558));
    expect(card("Red · attack").getByText("400")).toBeInTheDocument();
    expect(card("Blue · defence").getByText("558")).toBeInTheDocument();
    expect(
      card("Blue · defence").getByText("Blue, tournament score:"),
    ).toBeInTheDocument();

    receive(score(3, 60, 598));
    expect(card("Blue · defence").getByText("598")).toBeInTheDocument();
    expect(card("Blue · defence").queryByText("558")).not.toBeInTheDocument();
    expect(card("Red · attack").getByText("400")).toBeInTheDocument();
  });

  it("keeps the round on screen and says so when the connection is lost", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"));

    act(() => FakeEventSource.latest.drop());

    expect(status()).toHaveTextContent("Reconnecting…");
    expect(status()).toHaveTextContent(
      "what you see is the last state received",
    );
    expect(status().querySelector(".ca-live")).not.toBeInTheDocument();
    expect(screen.getByText("Round 07")).toBeInTheDocument();
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Attack, 2 of 6.",
    );
    // The round goes on at the referee: so does its clock.
    advance(3000);
    expect(roundClock()).toHaveTextContent("00:05");
  });
});

describe("LivePage, when the round is over", () => {
  it("freezes the clock and says the round is over", async () => {
    await openLive();
    connect();
    receive(opened(1));
    advance(2000);

    // Over 7 min 41 s after it opened.
    receive(finished(461));

    expect(roundClock()).toHaveTextContent("07:41");
    expect(status()).toHaveTextContent("Round overWaiting for the next round.");
    advance(120_000);
    expect(roundClock()).toHaveTextContent("07:41");
  });

  it.each<[string, LiveEvent[], string[]]>([
    [
      "the calm",
      [],
      [
        "Calm, done",
        "Attack, skipped",
        "Detection, skipped",
        "Repair, skipped",
        "Back to green, skipped",
        "Reveal, current phase",
      ],
    ],
    [
      "Red's turn",
      [phase(2, "attack")],
      [
        "Calm, done",
        "Attack, done",
        "Detection, skipped",
        "Repair, skipped",
        "Back to green, skipped",
        "Reveal, current phase",
      ],
    ],
    [
      "Blue's investigation",
      [phase(2, "attack"), phase(3, "in_progress"), blueCall(4, "logs")],
      [
        "Calm, done",
        "Attack, done",
        "Detection, done",
        "Repair, skipped",
        "Back to green, skipped",
        "Reveal, current phase",
      ],
    ],
    [
      "Blue's repair",
      [phase(2, "attack"), phase(3, "in_progress"), blueCall(4, "rollback")],
      [
        "Calm, done",
        "Attack, done",
        "Detection, done",
        "Repair, done",
        "Back to green, skipped",
        "Reveal, current phase",
      ],
    ],
    [
      "the recovery",
      [
        phase(2, "attack"),
        phase(3, "in_progress"),
        blueCall(4, "declare"),
        phase(5, "recovering"),
      ],
      [
        "Calm, done",
        "Attack, done",
        "Detection, done",
        "Repair, done",
        "Back to green, done",
        "Reveal, current phase",
      ],
    ],
  ])(
    "shows what a timeout during %s skipped",
    async (_name, played, expected) => {
      await openLive();
      connect();

      // Consecutive positions: a hole in the stream would make the round
      // incomplete, and what it skipped unknown.
      receive(opened(1), ...played, finished(played.length + 2));

      expect(segments()).toEqual(expected);
      expect(timeline()).toHaveAccessibleDescription(
        "Current phase: Reveal, 6 of 6.",
      );
      const skipped = within(timeline())
        .getAllByRole("listitem")
        .filter((item) => item.textContent.endsWith("skipped"));
      for (const item of skipped) {
        expect(item).toHaveClass(timelineStyles.skipped);
      }
    },
  );

  it("follows the stream into the next round", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), finished(30));

    receive(
      event(
        31,
        {
          type: "round.opened",
          data: round(ROUND_8, 8, { opened_at: clock(40) }),
        },
        { roundId: ROUND_8, at: clock(40) },
      ),
    );

    expect(screen.getByText("Round 08")).toBeInTheDocument();
    expect(status()).toHaveTextContent(/^Live$/);
    expect(timeline()).toHaveAccessibleDescription(
      "Current phase: Calm, 1 of 6.",
    );
    expect(roundClock()).toHaveTextContent("00:00");
    advance(2000);
    expect(roundClock()).toHaveTextContent("00:02");
  });
});

describe("LivePage, the rounds strip", () => {
  it("has one cell per round up to the current one, colored by winner", async () => {
    await openLive();
    connect();

    receive(
      pastRound(1, "round-1", 1, "blue"),
      pastRound(2, "round-2", 2, "red"),
      pastRound(3, "round-3", 3, null),
      opened(4, ROUND_7, 4),
    );

    expect(cells()).toEqual([
      "Round 1: won by Blue",
      "Round 2: won by Red",
      "Round 3: no winner",
      "Round 4: in progress",
    ]);
    const items = within(strip()).getAllByRole("listitem");
    expect(items[0]).toHaveClass(stripStyles.blue);
    expect(items[1]).toHaveClass(stripStyles.red);
    expect(items[0]).toHaveAttribute("title", "Round 1: won by Blue");
    // The round in flight pulses; the others do not.
    expect(items[3]).toHaveClass(stripStyles.playing, "ca-live");
    expect(items[3]).toHaveAttribute("aria-current", "step");
    expect(items[0]).not.toHaveClass("ca-live");
    expect(
      within(strip()).getByRole("heading", { name: "Rounds · Blue 1, Red 1" }),
    ).toBeInTheDocument();
  });

  it("colors the current round and stops its pulse when it finishes", async () => {
    await openLive();
    connect();
    receive(opened(1, ROUND_7, 1));

    receive(finished(2, ROUND_7, 1));

    const [cell] = within(strip()).getAllByRole("listitem");
    expect(cell).toHaveTextContent("Round 1: won by Red");
    expect(cell).toHaveClass(stripStyles.red);
    expect(cell).not.toHaveClass("ca-live");
    expect(
      within(strip()).getByRole("heading", { name: "Rounds · Blue 0, Red 1" }),
    ).toBeInTheDocument();
  });

  it("outlines the rounds it has no result for, and gives no count then", async () => {
    await openLive();
    connect();

    // The stream starts at round 7: the six before it were never received.
    receive(opened(1));

    expect(cells()).toEqual([
      "Round 1: result not loaded",
      "Round 2: result not loaded",
      "Round 3: result not loaded",
      "Round 4: result not loaded",
      "Round 5: result not loaded",
      "Round 6: result not loaded",
      "Round 7: in progress",
    ]);
    expect(within(strip()).getAllByRole("listitem")[0]).toHaveClass(
      stripStyles.unknown,
    );
    expect(
      within(strip()).getByRole("heading", { name: "Rounds" }),
    ).toBeInTheDocument();
  });

  it("keeps the cells of the mockup's twenty columns, and more for a longer tournament", async () => {
    await openLive();
    connect();

    receive(opened(1));
    expect(
      within(strip())
        .getByRole("list")
        .style.getPropertyValue("--strip-columns"),
    ).toBe("20");

    receive(finished(2), opened(3, ROUND_8, 24));
    expect(
      within(strip())
        .getByRole("list")
        .style.getPropertyValue("--strip-columns"),
    ).toBe("24");
  });
});

describe("LivePage, Red's answer sheet", () => {
  /**
   * What the attack of the fixtures could be recognized by anywhere on the
   * page: its kind and Red's justification.
   */
  const SECRETS = [
    "network_latency",
    "Network latency",
    "Blue missed two network faults",
  ];
  /**
   * Its target and its intensity. The service traffic map names the three
   * services by design, and its own tests check that it renders the same
   * whatever the attack, so these are looked for everywhere but there.
   */
  const TARGET_AND_INTENSITY = ["notifier", "600"];

  /** The page as HTML, without the service traffic map. */
  function withoutTrafficMap(): string {
    const label = screen
      .getByRole("region", { name: "Service traffic map" })
      .getAttribute("aria-labelledby");
    const copy = document.body.cloneNode(true) as HTMLElement;
    const map = copy.querySelector(`[aria-labelledby="${label}"]`);
    expect(map).not.toBeNull();
    map?.remove();
    return copy.innerHTML;
  }

  /** Fails if anything on the page gives the attack of the fixtures away. */
  function expectAttackHidden(): void {
    for (const secret of SECRETS) {
      expect(document.body.innerHTML).not.toContain(secret);
    }
    const rest = withoutTrafficMap();
    for (const secret of TARGET_AND_INTENSITY) {
      expect(rest).not.toContain(secret);
    }
  }

  it("keeps the attack out of the page while the round is played", async () => {
    await openLive();
    connect();

    receive(opened(1), phase(2, "attack"), attack(3), phase(4, "in_progress"));

    const sheet = within(strip());
    expect(sheet.getByText("Red's answer sheet")).toBeInTheDocument();
    expect(sheet.getByText("hidden")).toHaveClass(stripStyles.masked);
    expectAttackHidden();
  });

  it("offers no way to reveal it before the end", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), phase(3, "in_progress"));

    const reveal = within(strip()).getByRole("button", { name: "Reveal" });
    expect(reveal).toBeDisabled();
    expect(
      within(strip()).getByText("Revealed when the round is over."),
    ).toBeInTheDocument();

    act(() => reveal.click());

    expect(within(strip()).getByText("hidden")).toBeInTheDocument();
    expectAttackHidden();
  });

  it("reveals the fault and its target when the round is finished", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), phase(3, "in_progress"));
    const chip = within(strip()).getByText("hidden");

    receive(finished(30));

    // The same element, so that the blur lifts instead of being replaced.
    expect(chip).toHaveTextContent("Network latency · notifier");
    expect(chip).not.toHaveClass(stripStyles.masked);
    expect(
      within(strip()).queryByRole("button", { name: "Reveal" }),
    ).not.toBeInTheDocument();
  });

  it("says so when a round ended without an attack", async () => {
    await openLive();
    connect();

    receive(opened(1), finished(2));

    const chip = within(strip()).getByText("no attack recorded");
    expect(chip).not.toHaveClass(stripStyles.masked);
    expect(
      within(strip()).queryByRole("button", { name: "Reveal" }),
    ).not.toBeInTheDocument();
  });

  it("hides the sheet again for the next round", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), finished(3));
    expect(
      within(strip()).getByText("Network latency · notifier"),
    ).toBeInTheDocument();

    receive(opened(4, ROUND_8, 8), attack(5, { roundId: ROUND_8 }));

    expect(within(strip()).getByText("hidden")).toHaveClass(stripStyles.masked);
    expect(
      within(strip()).getByRole("button", { name: "Reveal" }),
    ).toBeDisabled();
    expectAttackHidden();
  });
});

describe("LivePage, the blocks", () => {
  it("places one titled card per block, in the order of the mockup", async () => {
    await openLive();

    const regions = screen
      .getAllByRole("region")
      .map((region) => region.getAttribute("aria-labelledby"))
      .map((id) => document.getElementById(id ?? "")?.textContent);

    expect(regions).toEqual([ARENA, ...BLOCKS, "Rounds"]);
    for (const block of [ARENA, ...BLOCKS]) {
      expect(
        card(block).getByRole("heading", { level: 2, name: block }),
      ).toBeInTheDocument();
    }
  });

  it("pairs them in rows: agents, searches and map, chart and usage", async () => {
    await openLive();

    const rowOf = (name: string) =>
      screen.getByRole("region", { name }).parentElement;

    expect(rowOf("Red · attack")).toBe(rowOf("Blue · defence"));
    expect(rowOf("Blue's searches, live")).toBe(rowOf("Service traffic map"));
    expect(rowOf("p95 latency · gateway")).toBe(rowOf("Claude usage"));
    expect(rowOf("Red · attack")).not.toBe(rowOf("Blue's searches, live"));
    expect(rowOf("Blue's searches, live")).not.toBe(
      rowOf("p95 latency · gateway"),
    );
    // A block is the direct child of its row: the row sizes the card.
    for (const block of BLOCKS) {
      expect(rowOf(block)?.children).toHaveLength(2);
    }
  });

  it("puts the arena alone in its row, right above the agent cards", async () => {
    await openLive();

    const row = screen.getByRole("region", { name: ARENA }).parentElement;

    expect(row?.children).toHaveLength(1);
    expect(row?.nextElementSibling).toBe(
      screen.getByRole("region", { name: "Red · attack" }).parentElement,
    );
  });
});

describe("LivePage, the sample round", () => {
  it("is off by default", async () => {
    await openLive();

    expect(page().queryByText("Sample data")).not.toBeInTheDocument();
    expect(liveStore.getState().roundOrder).toEqual([]);
  });

  it("plays under a Sample data badge with ?demo=1", async () => {
    renderApp("/live?demo=1");
    await screen.findByRole("heading", { level: 1, name: "Live" });
    await act(async () => {});

    expect(await screen.findByText("Round 07")).toBeInTheDocument();
    expect(status()).toHaveTextContent("Live");
    expect(status()).toHaveTextContent("Sample data");
    expect(status()).toHaveTextContent(
      "A sample round played in this browser, not by the referee.",
    );
    expect(cells().slice(-4)).toEqual([
      "Round 4: won by Blue",
      "Round 5: won by Red",
      "Round 6: won by Blue",
      "Round 7: in progress",
    ]);
  });

  it("ignores any other value of the parameter", async () => {
    await openLive("/live?demo=0");

    expect(page().queryByText("Sample data")).not.toBeInTheDocument();
    expect(liveStore.getState().roundOrder).toEqual([]);
  });
});
