import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { Profiler } from "react";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import {
  ROUND_7,
  ROUND_8,
  attack,
  event,
  finished,
  opened,
  slo,
  text,
  toolCall,
  toolResult,
  usage,
} from "../../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../../live/index.ts";
import { initialLiveState } from "../../../live/store.ts";
import { fakeReducedMotion } from "../../../motion/testing.ts";
import { renderApp } from "../../../test/renderApp.tsx";
import type { Phase, Side } from "../../../types/index.ts";
import { AgentCard } from "./AgentCard.tsx";
import { AgentStats } from "./AgentStats.tsx";
import cardStyles from "./AgentCard.module.css";
import { TICK_MS } from "./reasoning.ts";
import terminalStyles from "./ReasoningTerminal.module.css";
import { WRITING_QUIET_MS } from "./writing.ts";

const RED = "Red · attack";
const BLUE = "Blue · defence";
const NAMES: Record<Side, string> = { red: RED, blue: BLUE };

/**
 * Opens the screen inside the real shell. The route is loaded with real
 * timers; time is then the test's, before any event is received.
 */
async function openLive(path = "/live") {
  renderApp(path);
  await screen.findByRole("heading", { level: 1, name: "Live" });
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

function phase(seq: number, name: Phase): LiveEvent {
  return event(seq, { type: "round.phase", data: { phase: name } });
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

const cardOf = (side: Side) =>
  screen.getByRole("region", { name: NAMES[side] });
const card = (side: Side) => within(cardOf(side));

/** The state line of a card. */
const stateOf = (side: Side) =>
  cardOf(side).querySelector(`.${cardStyles.state}`)?.textContent;

const terminal = (side: Side) =>
  screen.getByRole("group", {
    name: side === "red" ? "Red's reasoning" : "Blue's reasoning",
  });

/** What is typed on screen of the current line, without its prompt. */
function typed(side: Side): string | undefined {
  const current = terminal(side).querySelector(`.${terminalStyles.current}`);
  const onScreen = current?.matches('[aria-hidden="true"]')
    ? current
    : current?.querySelector('[aria-hidden="true"]');
  return onScreen?.textContent.replace(/^› ?/, "");
}

/** The muted lines, typed earlier. */
const pastLines = (side: Side) =>
  Array.from(
    terminal(side).querySelectorAll(`.${terminalStyles.past}`),
    (line) => line.textContent,
  );

/** What the live region of a terminal says. */
const announced = (side: Side) =>
  cardOf(side).querySelector('[aria-live="polite"]')?.textContent;

/** The value of a number under the terminal, by its label. */
const stat = (side: Side, label: string) =>
  card(side).getByText(label, { selector: "dt" }).nextElementSibling;

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("AgentCard, before a round", () => {
  it("shows both cards empty, without sample values", async () => {
    await openLive();

    for (const side of ["red", "blue"] as const) {
      expect(stateOf(side)).toBe("Connecting…");
      expect(
        within(terminal(side)).getByText("No round in progress."),
      ).toBeInTheDocument();
      expect(card(side).getByText("not known yet")).toBeInTheDocument();
      expect(card(side).getAllByText("nothing yet")).toHaveLength(4);
      expect(terminal(side).querySelector(".ca-caret")).toBeNull();
    }
    expect(card("red").queryByText("attack", { selector: "dt" })).toBeNull();
    expect(stat("blue", "Tool calls")).toHaveTextContent("–nothing yet");
    expect(stat("red", "Thinking")).toHaveTextContent("–nothing yet");
  });

  it("waits for a round once connected, and says when the stream is lost", async () => {
    await openLive();

    connect();
    expect(stateOf("red")).toBe("Waiting for a round");
    expect(stateOf("blue")).toBe("Waiting for a round");

    receive(opened(1));
    act(() => FakeEventSource.latest.drop());
    expect(stateOf("red")).toBe("Disconnected");
    expect(stateOf("blue")).toBe("Disconnected");
  });

  it("keeps the title of the card as the heading of its region", async () => {
    await openLive();

    expect(
      card("red").getByRole("heading", { level: 2, name: RED }),
    ).toBeInTheDocument();
    expect(
      card("blue").getByRole("heading", { level: 2, name: BLUE }),
    ).toBeInTheDocument();
  });
});

describe("AgentCard, the reasoning", () => {
  it("types the text of several events, before and after a tool call", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"), phase(3, "in_progress"));

    receive(text(4, "blue", "The p95 is "));
    expect(typed("blue")).toBe("");
    advance(TICK_MS);
    expect(typed("blue")).toBe("The");

    receive(text(5, "blue", "above 300 ms.\n"));
    advance(TICK_MS);
    expect(typed("blue")).toBe("The p9");
    advance(10 * TICK_MS);
    expect(typed("blue")).toBe("The p95 is above 300 ms.");

    receive(blueCall(6, "logs"), toolResult(7, "call-6"));
    receive(
      text(8, "blue", "tasks is waiting for "),
      text(9, "blue", "notifier."),
    );
    advance(TICK_MS);
    expect(pastLines("blue")).toEqual(["The p95 is above 300 ms."]);
    expect(typed("blue")).toBe("tas");
    advance(10 * TICK_MS);
    expect(typed("blue")).toBe("tasks is waiting for notifier.");
    expect(stateOf("blue")).toBe("Investigating · 1 search");

    // Nothing of Blue's text in Red's terminal.
    expect(terminal("red")).not.toHaveTextContent("p95");
  });

  it("mutes the earlier lines and ends the current one with the caret", async () => {
    await openLive();
    connect();
    receive(opened(1));

    receive(
      text(2, "red", "Reading the history.\nBlue missed 2 faults.\nChoice"),
    );
    advance(20 * TICK_MS);

    expect(pastLines("red")).toEqual([
      "Reading the history.",
      "Blue missed 2 faults.",
    ]);
    expect(typed("red")).toBe("Choice");
    const carets = terminal("red").querySelectorAll(".ca-caret");
    expect(carets).toHaveLength(1);
    expect(carets[0].parentElement?.textContent).toBe("› Choice");
    expect(carets[0]).toHaveClass(terminalStyles.redCaret);
  });

  it("shows a prompt and the caret while the side has written nothing", async () => {
    await openLive();
    connect();
    receive(opened(1));

    expect(
      within(terminal("blue")).getByText("Nothing written yet."),
    ).toBeInTheDocument();
    expect(terminal("blue").querySelectorAll(".ca-caret")).toHaveLength(1);
  });

  it("gives assistive technology the lines as received and announces each complete one once", async () => {
    await openLive();
    connect();
    receive(opened(1));

    receive(text(2, "blue", "All green.\nWatching the p95"));
    advance(TICK_MS);

    // Read as received, however little of it is typed.
    expect(
      within(terminal("blue")).getByText("All green."),
    ).toBeInTheDocument();
    expect(
      within(terminal("blue")).getByText("Watching the p95"),
    ).toBeInTheDocument();
    expect(announced("blue")).toBe("Blue: All green.");

    advance(5 * TICK_MS);
    expect(announced("blue")).toBe("Blue: All green.");

    receive(text(3, "blue", " and the errors.\n"));
    advance(TICK_MS);
    expect(announced("blue")).toBe("Blue: Watching the p95 and the errors.");
    expect(announced("red")).toBe("");
  });

  it("wraps a very long line without spaces instead of losing it", async () => {
    await openLive();
    connect();
    receive(opened(1));

    receive(text(2, "blue", "x".repeat(2500)));
    advance(20 * TICK_MS);

    expect(pastLines("blue")).toEqual(["x".repeat(2000)]);
    expect(typed("blue")).toBe("x".repeat(500));
  });

  it("shows the text at once under reduced motion", async () => {
    fakeReducedMotion(true);
    await openLive();
    connect();
    receive(opened(1));

    receive(text(2, "blue", "All green. I am watching the p95."));

    expect(typed("blue")).toBe("All green. I am watching the p95.");
  });

  it("stays at the end of the reasoning unless the spectator scrolled up", async () => {
    await openLive();
    connect();
    receive(opened(1));
    const scroller = terminal("blue");
    let height = 100;
    let top = 0;
    Object.defineProperty(scroller, "scrollHeight", { get: () => height });
    Object.defineProperty(scroller, "clientHeight", { get: () => 50 });
    Object.defineProperty(scroller, "scrollTop", {
      get: () => top,
      set: (value: number) => {
        top = value;
      },
    });

    receive(text(2, "blue", "One.\n"));
    advance(TICK_MS);
    expect(top).toBe(100);

    // The spectator scrolls up to read.
    top = 10;
    fireEvent.scroll(scroller);
    height = 200;
    receive(text(3, "blue", "Two.\n"));
    advance(TICK_MS);
    expect(top).toBe(10);

    // Back at the end: it follows again.
    top = 150;
    fireEvent.scroll(scroller);
    height = 300;
    receive(text(4, "blue", "Three.\n"));
    advance(TICK_MS);
    expect(top).toBe(300);
  });
});

describe("AgentCard, Red's attack", () => {
  /** Everything the attack of the fixtures could be recognized by. */
  const SECRETS = [
    "network_latency",
    "Network latency",
    "notifier",
    "600",
    "Blue missed two network faults",
  ];

  /**
   * Fails if either card, its live region included, gives the attack away.
   * The rest of the page is checked by LivePage.test.tsx: the service
   * traffic map names the three services by design.
   */
  function expectCardsKeepTheSecret(): void {
    for (const side of ["red", "blue"] as const) {
      const html = cardOf(side).outerHTML;
      for (const secret of SECRETS) {
        expect(html).not.toContain(secret);
      }
    }
  }

  it("says the attack is not sent yet during Red's turn", async () => {
    await openLive();
    connect();

    receive(opened(1), phase(2, "attack"));

    expect(stateOf("red")).toBe("Thinking…");
    expect(
      card("red").getByText("attack", { selector: "dt" }).nextElementSibling,
    ).toHaveTextContent("not sent yet");
    expect(stat("red", "Attacks")).toHaveTextContent("0");
  });

  it("masks it while the round is played, with nothing to derive it from", async () => {
    await openLive();
    connect();

    receive(opened(1), phase(2, "attack"), attack(3), phase(4, "in_progress"));

    const line = card("red").getByText("attack", { selector: "dt" })
      .nextElementSibling as HTMLElement;
    expect(
      within(line).getByText("type=███████ target=██████"),
    ).toHaveAttribute("aria-hidden", "true");
    expect(line).toHaveTextContent("hidden until the round is over");
    expect(card("red").getByText("accepted · within bounds")).toBeVisible();
    expect(stateOf("red")).toBe("Watching the impact");
    expect(stat("red", "Attacks")).toHaveTextContent("1");
    expectCardsKeepTheSecret();
  });

  it("reveals the attack and Red's reason when the round is over", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), phase(3, "in_progress"));

    receive(finished(30));

    const line = card("red").getByText("attack", { selector: "dt" })
      .nextElementSibling as HTMLElement;
    expect(line).toHaveTextContent(
      "type=network_latency target=notifier intensity=600",
    );
    expect(line).toHaveClass(terminalStyles.revealed);
    const why = card("red").getByText("why", { selector: "dt" })
      .nextElementSibling as HTMLElement;
    expect(why).toHaveTextContent("Blue missed two network faults out of six.");
    expect(why).toHaveClass(terminalStyles.revealed);
    expect(card("red").queryByText("type=███████ target=██████")).toBeNull();
  });

  it("says so when a round ended without an attack", async () => {
    await openLive();
    connect();

    receive(opened(1), finished(2));

    expect(
      card("red").getByText("attack", { selector: "dt" }).nextElementSibling,
    ).toHaveTextContent("none recorded");
    expect(stat("red", "Attacks")).toHaveTextContent("0");
  });

  it("masks the attack of the next round again", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), finished(3));

    receive(opened(4, ROUND_8, 8), attack(5, { roundId: ROUND_8 }));

    expectCardsKeepTheSecret();
    expect(card("red").getByText("type=███████ target=██████")).toBeVisible();
  });
});

describe("AgentCard, the end of a round", () => {
  it("says who won a round that ended on time, and stops the caret", async () => {
    await openLive();
    connect();
    receive(
      opened(1),
      phase(2, "attack"),
      attack(3),
      phase(4, "in_progress"),
      text(5, "blue", "Still looking"),
      blueCall(6, "pods"),
    );
    advance(20 * TICK_MS);
    expect(stateOf("blue")).toBe("Investigating · 1 search");

    // The time ran out: Red wins (fixtures).
    receive(finished(7));

    expect(stateOf("red")).toBe("Round won");
    expect(stateOf("blue")).toBe("Round lost");
    expect(
      cardOf("red").querySelector(`.${cardStyles.success}`),
    ).not.toBeNull();
    expect(document.querySelectorAll(".ca-caret")).toHaveLength(0);
    // Its last words, never ended by a line break, are announced now.
    expect(announced("blue")).toBe("Blue: Still looking");
    expect(typed("blue")).toBe("Still looking");
  });

  it("says the side wrote nothing when that is the case", async () => {
    await openLive();
    connect();

    receive(opened(1), finished(2));

    expect(
      within(terminal("blue")).getByText("No reasoning was received."),
    ).toBeInTheDocument();
  });
});

describe("AgentCard, the state line", () => {
  it("follows Blue from its first words to the return to green", async () => {
    await openLive();
    connect();

    receive(opened(1));
    expect(stateOf("blue")).toBe("Not started yet");

    receive(text(2, "blue", "All green.\n"));
    expect(stateOf("blue")).toBe("Watching");

    receive(phase(3, "attack"), attack(4), phase(5, "in_progress"));
    expect(stateOf("blue")).toBe("Watching");

    // A refused call is not a search.
    receive(toolCall(6, "call-6", "blue", true));
    expect(stateOf("blue")).toBe("Watching");

    receive(toolCall(7, "call-7"), blueCall(8, "promql"));
    expect(stateOf("blue")).toBe("Investigating · 2 searches");

    receive(blueCall(9, "declare"));
    expect(stateOf("blue")).toBe("Repairing");

    receive(phase(10, "recovering"));
    expect(stateOf("blue")).toBe("Waiting for green");
  });

  it("follows Red from its turn to the result", async () => {
    await openLive();
    connect();

    receive(opened(1));
    expect(stateOf("red")).toBe("Waiting for its turn");

    receive(text(2, "red", "Reading the history."));
    expect(stateOf("red")).toBe("Thinking…");
    const dot = cardOf("red").querySelector(`.${cardStyles.dot}`);
    expect(dot).toHaveClass(cardStyles.red, "ca-live");

    advance(WRITING_QUIET_MS);
    expect(stateOf("red")).toBe("Waiting for its turn");
    expect(dot).toHaveClass(cardStyles.muted);
    expect(dot).not.toHaveClass("ca-live");

    receive(phase(3, "attack"));
    expect(stateOf("red")).toBe("Thinking…");

    receive(attack(4), phase(5, "in_progress"));
    expect(stateOf("red")).toBe("Watching the impact");

    receive(phase(6, "recovering"));
    expect(stateOf("red")).toBe("Waiting for the result");
  });

  it("ignores the connection to the referee during the sample round", async () => {
    renderApp("/live?demo=1");
    await screen.findByRole("heading", { level: 1, name: "Live" });
    await act(async () => {});

    act(() => FakeEventSource.latest.failWithHttpError());

    expect(await screen.findByText("Round 07")).toBeInTheDocument();
    expect(stateOf("red")).not.toBe("Disconnected");
    expect(stateOf("blue")).not.toBe("Disconnected");
    expect(stateOf("blue")).toBe("Watching");
  });
});

describe("AgentCard, the numbers", () => {
  it("counts tokens, tool calls, actions, attacks and thinking time", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      usage(2, "red"),
      usage(3, "blue"),
      usage(4, "blue"),
      toolCall(5, "call-5"),
      toolCall(6, "call-6", "blue", true),
      blueCall(7, "restart"),
      blueCall(8, "declare"),
    );

    expect(stat("blue", "Input tokens")).toHaveTextContent("3,020");
    expect(stat("blue", "Input tokens")).toHaveAttribute(
      "title",
      "2,000 new, 20 written to the prompt cache, 1,000 read from it",
    );
    expect(stat("blue", "Output tokens")).toHaveTextContent("200");
    expect(stat("blue", "Tool calls")).toHaveTextContent("4 · 1 refused");
    expect(stat("blue", "Actions")).toHaveTextContent(/^1$/);

    expect(stat("red", "Input tokens")).toHaveTextContent("1,510");
    expect(stat("red", "Output tokens")).toHaveTextContent("100");
    expect(stat("red", "Attacks")).toHaveTextContent(/^0$/);
    expect(stat("red", "Thinking")).toHaveTextContent("2.0 s");

    expect(card("red").getByText("claude-red")).toHaveTextContent(
      "Model: claude-red",
    );
    expect(card("blue").getByText("claude-blue")).toHaveTextContent(
      "Model: claude-blue",
    );
    // No limit is shown: the stream does not say what they are.
    expect(cardOf("blue")).not.toHaveTextContent("/ 30");
    expect(cardOf("blue")).not.toHaveTextContent("/ 4");
  });

  it("shows Blue's limits once they are known", () => {
    ingest(liveStore, [
      opened(1),
      toolCall(2, "call-2"),
      toolCall(3, "call-3", "blue", true),
      blueCall(4, "scale"),
    ]);

    render(
      <AgentStats
        roundId={ROUND_7}
        side="blue"
        limits={{ calls: 30, actions: 4 }}
      />,
    );

    expect(
      screen.getByText("Tool calls", { selector: "dt" }).nextElementSibling,
    ).toHaveTextContent("3 / 30 · 1 refused");
    expect(
      screen.getByText("Actions", { selector: "dt" }).nextElementSibling,
    ).toHaveTextContent("1 / 4");
  });

  it("shows zeros, not dashes, once a round is open", async () => {
    await openLive();
    connect();

    receive(opened(1));

    expect(stat("blue", "Input tokens")).toHaveTextContent(/^0$/);
    expect(stat("blue", "Tool calls")).toHaveTextContent(/^0$/);
    expect(stat("red", "Thinking")).toHaveTextContent("0.0 s");
  });
});

describe("AgentCard, rendering", () => {
  function renderCards(onRender: Record<Side, () => void>) {
    return render(
      <MemoryRouter>
        <Profiler id="red" onRender={onRender.red}>
          <AgentCard side="red" />
        </Profiler>
        <Profiler id="blue" onRender={onRender.blue}>
          <AgentCard side="blue" />
        </Profiler>
      </MemoryRouter>,
    );
  }

  it("renders only the card whose side writes, once per tick at most", () => {
    vi.useFakeTimers();
    const renders = { red: vi.fn(), blue: vi.fn() };
    renderCards(renders);
    connect();
    receive(opened(1), text(2, "red", "Red wrote this before."));
    advance(WRITING_QUIET_MS + 20 * TICK_MS);
    renders.red.mockClear();
    renders.blue.mockClear();

    receive(
      text(3, "blue", "Blue writes a line that takes a while to type.\n"),
    );
    advance(10 * TICK_MS);

    expect(renders.red).not.toHaveBeenCalled();
    // Once when Blue starts writing, then once per tick.
    expect(renders.blue.mock.calls.length).toBeGreaterThan(1);
    expect(renders.blue.mock.calls.length).toBeLessThanOrEqual(11);

    // Neither card renders for what it does not show.
    advance(WRITING_QUIET_MS);
    renders.red.mockClear();
    renders.blue.mockClear();
    receive(slo(4, 660));
    expect(renders.red).not.toHaveBeenCalled();
    expect(renders.blue).not.toHaveBeenCalled();
    receive(blueCall(5, "logs"));
    expect(renders.red).not.toHaveBeenCalled();
  });

  it("leaves no timer behind when the cards go", () => {
    vi.useFakeTimers();
    const { unmount } = renderCards({ red: () => {}, blue: () => {} });
    connect();
    receive(opened(1), text(2, "blue", "A line typed when the cards go."));
    advance(TICK_MS);
    expect(vi.getTimerCount()).toBeGreaterThan(0);

    unmount();

    expect(vi.getTimerCount()).toBe(0);
  });
});
