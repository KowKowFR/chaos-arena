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
  TOURNAMENT,
  attack,
  event,
  finished,
  opened,
  pricedUsage,
  slo,
  text,
  toolCall,
  toolResult,
  usage,
} from "../../../live/fixtures.ts";
import {
  ingest,
  liveStore,
  selectAgentText,
  selectCurrentRoundId,
  type LiveEvent,
} from "../../../live/index.ts";
import { messages } from "../../../i18n/index.ts";
import { initialLiveState } from "../../../live/store.ts";
import { fakeReducedMotion } from "../../../motion/testing.ts";
import { renderApp } from "../../../test/renderApp.tsx";
import type { Phase, Side, Tournament } from "../../../types/index.ts";
import { SAMPLE_PAUSE_MS, playSampleMatch } from "../demo/playSampleMatch.ts";
import { SAMPLE_ROUND_MS } from "../demo/sampleRound.ts";
import { AgentCard } from "./AgentCard.tsx";
import { AgentStats } from "./AgentStats.tsx";
import cardStyles from "./AgentCard.module.css";
import { TICK_MS } from "./reasoning.ts";
import terminalStyles from "./ReasoningTerminal.module.css";
import { WRITING_QUIET_MS } from "./writing.ts";

const RED = "Red · attaque";
const BLUE = "Blue · défense";
const NAMES: Record<Side, string> = { red: RED, blue: BLUE };

/**
 * Opens the screen inside the real shell. The route is loaded with real
 * timers; time is then the test's, before any event is received.
 */
async function openLive(path = "/live") {
  renderApp(path);
  await screen.findByRole("heading", { level: 1, name: "En direct" });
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
    name: side === "red" ? "Raisonnement de Red" : "Raisonnement de Blue",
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

/** The label of the cost of the round, found by what it says to everyone. */
const costTerm = (side: Side) =>
  card(side).getByText("Coût de cette manche").closest("dt") as HTMLElement;
/** The cost of the round, as on screen. */
const costOf = (side: Side) => costTerm(side).nextElementSibling;

/** The text of `element` a screen reader reads: without what it hides. */
function spoken(element: Element | null): string {
  const copy = element?.cloneNode(true) as Element | undefined;
  copy?.querySelectorAll('[aria-hidden="true"]').forEach((node) => {
    node.remove();
  });
  return copy?.textContent ?? "";
}

/** The cost of the round as a screen reader reads it: the term, the value. */
const heard = (side: Side) =>
  `${spoken(costTerm(side))}, ${spoken(costOf(side))}`;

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
      expect(stateOf(side)).toBe("Connexion…");
      expect(
        within(terminal(side)).getByText("Aucune manche en cours."),
      ).toBeInTheDocument();
      expect(card(side).getByText("pas encore connu")).toBeInTheDocument();
      // Four numbers and the cost of the round.
      expect(card(side).getAllByText("rien pour l'instant")).toHaveLength(5);
      expect(costOf(side)).toHaveTextContent("–rien pour l'instant");
      expect(terminal(side).querySelector(".ca-caret")).toBeNull();
    }
    expect(card("red").queryByText("attaque", { selector: "dt" })).toBeNull();
    expect(stat("blue", "Appels d'outils")).toHaveTextContent(
      "–rien pour l'instant",
    );
    expect(stat("red", "Réflexion")).toHaveTextContent("–rien pour l'instant");
  });

  it("waits for a round once connected, and says when the stream is lost", async () => {
    await openLive();

    connect();
    expect(stateOf("red")).toBe("En attente d'une manche");
    expect(stateOf("blue")).toBe("En attente d'une manche");

    receive(opened(1));
    act(() => FakeEventSource.latest.drop());
    expect(stateOf("red")).toBe("Déconnecté");
    expect(stateOf("blue")).toBe("Déconnecté");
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
    expect(stateOf("blue")).toBe("Enquête · 1 recherche");

    // Nothing of Blue's text in Red's terminal.
    expect(terminal("red")).not.toHaveTextContent("p95");
  });

  it("mutes the earlier lines and ends the current one with the caret", async () => {
    await openLive();
    connect();
    receive(opened(1));

    receive(text(2, "blue", "All green.\nWatching the p95.\nStill"));
    advance(20 * TICK_MS);

    expect(pastLines("blue")).toEqual(["All green.", "Watching the p95."]);
    expect(typed("blue")).toBe("Still");
    const carets = terminal("blue").querySelectorAll(".ca-caret");
    expect(carets).toHaveLength(1);
    expect(carets[0].parentElement?.textContent).toBe("› Still");
    expect(carets[0]).toHaveClass(terminalStyles.blueCaret);
  });

  it("shows a prompt and the caret while the side has written nothing", async () => {
    await openLive();
    connect();
    receive(opened(1));

    expect(
      within(terminal("blue")).getByText("Rien d'écrit pour l'instant."),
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
    expect(announced("blue")).toBe("Blue : All green.");

    advance(5 * TICK_MS);
    expect(announced("blue")).toBe("Blue : All green.");

    receive(text(3, "blue", " and the errors.\n"));
    advance(TICK_MS);
    expect(announced("blue")).toBe("Blue : Watching the p95 and the errors.");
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
    "Latence réseau",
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

    expect(stateOf("red")).toBe("Réfléchit…");
    expect(
      card("red").getByText("attaque", { selector: "dt" }).nextElementSibling,
    ).toHaveTextContent("pas encore envoyée");
    expect(stat("red", "Attaques")).toHaveTextContent("0");
  });

  it("masks it while the round is played, with nothing to derive it from", async () => {
    await openLive();
    connect();

    receive(opened(1), phase(2, "attack"), attack(3), phase(4, "in_progress"));

    const line = card("red").getByText("attaque", { selector: "dt" })
      .nextElementSibling as HTMLElement;
    expect(
      within(line).getByText("type=███████ target=██████"),
    ).toHaveAttribute("aria-hidden", "true");
    expect(line).toHaveTextContent("masquée jusqu'à la fin de la manche");
    expect(card("red").getByText("acceptée · dans les limites")).toBeVisible();
    expect(stateOf("red")).toBe("Observe l'impact");
    expect(stat("red", "Attaques")).toHaveTextContent("1");
    expectCardsKeepTheSecret();
  });

  it("reveals the attack and Red's reason when the round is over", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), phase(3, "in_progress"));

    receive(finished(30));

    const line = card("red").getByText("attaque", { selector: "dt" })
      .nextElementSibling as HTMLElement;
    expect(line).toHaveTextContent(
      "type=network_latency target=notifier intensity=600",
    );
    expect(line).toHaveClass(terminalStyles.revealed);
    const why = card("red").getByText("pourquoi", { selector: "dt" })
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
      card("red").getByText("attaque", { selector: "dt" }).nextElementSibling,
    ).toHaveTextContent("aucune enregistrée");
    expect(stat("red", "Attaques")).toHaveTextContent("0");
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

describe("AgentCard, Red's reasoning", () => {
  /** What Red writes while the round is played: its target and its fault. */
  const PLAN = [
    "Blue never reads the logs of notifier.",
    "Choice: network_latency on notifier, 600 ms.",
  ];
  /** Its last words in the round, never ended by a line break. */
  const LAST_WORDS = "Blue is looking at tasks: it will not find it.";
  /** What stands for it, whatever it is. */
  const MASK = "████████ ██████ ███ ███████";
  /** The first line Red writes in the sample round (demo/sampleRound.ts). */
  const SAMPLE_START =
    "Reading the history: Blue missed 2 network faults out of 6.";

  /** The masked line of Red's terminal, or `null`. */
  const maskedLine = () =>
    terminal("red").querySelector<HTMLElement>(`.${terminalStyles.masked}`);

  /**
   * The page as HTML, without the service traffic map, which names the three
   * services by design (as in LivePage.test.tsx).
   */
  function withoutTrafficMap(): string {
    const label = screen
      .getByRole("region", { name: "Carte du trafic des services" })
      .getAttribute("aria-labelledby");
    const copy = document.body.cloneNode(true) as HTMLElement;
    const map = copy.querySelector(`[aria-labelledby="${label}"]`);
    expect(map).not.toBeNull();
    map?.remove();
    return copy.innerHTML;
  }

  /**
   * Fails if the page holds anything Red wrote or the name of its fault, if
   * anything but the traffic map names its target or its intensity, or if
   * the live region of Red's card says anything.
   */
  function expectReasoningHidden(): void {
    const page = document.body.innerHTML;
    for (const secret of [...PLAN, LAST_WORDS, "network_latency"]) {
      expect(page).not.toContain(secret);
    }
    const rest = withoutTrafficMap();
    for (const secret of ["notifier", "600"]) {
      expect(rest).not.toContain(secret);
    }
    expect(announced("red")).toBe("");
  }

  it("keeps what Red writes off the page while the round is played", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"));

    receive(text(3, "red", `${PLAN[0]}\nChoice: network_`));
    receive(text(4, "red", "latency on notifier, 600 ms.\n"));
    advance(5 * TICK_MS);

    // The store has it, the page does not.
    expect(selectAgentText(ROUND_7, "red")(liveStore.getState())).toBe(
      `${PLAN.join("\n")}\n`,
    );
    expectReasoningHidden();

    receive(attack(5), phase(6, "in_progress"), text(7, "red", LAST_WORDS));
    advance(20 * TICK_MS);
    expectReasoningHidden();

    receive(phase(8, "recovering"));
    advance(20 * TICK_MS);
    expectReasoningHidden();
  });

  it("shows that Red is at work, with fixed blocks in place of its text", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"));

    // Before its first words, the terminal says so, as Blue's does.
    expect(
      within(terminal("red")).getByText("Rien d'écrit pour l'instant."),
    ).toBeInTheDocument();
    expect(maskedLine()).toBeNull();

    receive(usage(3, "red"), text(4, "red", PLAN[0]));

    expect(stateOf("red")).toBe("Réfléchit…");
    expect(cardOf("red").querySelector(`.${cardStyles.dot}`)).toHaveClass(
      "ca-live",
    );
    expect(stat("red", "Tokens en sortie")).toHaveTextContent("100");
    expect(
      within(terminal("red")).queryByText("Rien d'écrit pour l'instant."),
    ).toBeNull();
    // Its prompt, the blocks and its caret, hidden from assistive
    // technology, which hears this instead.
    const onScreen = maskedLine()?.querySelector('[aria-hidden="true"]');
    expect(onScreen).toHaveTextContent(`› ${MASK}`);
    expect(onScreen?.querySelector(".ca-caret")).toHaveClass(
      terminalStyles.redCaret,
    );
    expect(
      within(terminal("red")).getByText("Masqué jusqu'à la fin de la manche."),
    ).toBeInTheDocument();

    // The same line, however much Red writes.
    receive(text(5, "red", `\n${PLAN[1]}\n${LAST_WORDS}`.repeat(30)));
    advance(20 * TICK_MS);
    expect(
      terminal("red").querySelectorAll(`.${terminalStyles.masked}`),
    ).toHaveLength(1);
    expect(maskedLine()?.textContent).toBe(
      `› ${MASK}Masqué jusqu'à la fin de la manche.`,
    );
  });

  it("shows the masked line from Red's first model call while its text is held", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"));

    // The referee holds Red's text until the round is finished: a model
    // call, which is public, is all the page receives of Red's writing.
    receive(usage(3, "red"));

    expect(
      within(terminal("red")).queryByText("Nothing written yet."),
    ).toBeNull();
    expect(maskedLine()?.textContent).toBe(
      `› ${MASK}${messages.live.agents.terminal.maskedLabel}`,
    );
    expectReasoningHidden();

    // At the end of the round its text is released and shown, as before.
    receive(text(4, "red", `${PLAN.join("\n")}\n${LAST_WORDS}`), finished(5));

    expect(maskedLine()).toBeNull();
    expect(pastLines("red")).toEqual(PLAN);
    expect(typed("red")).toBe(LAST_WORDS);
  });

  it("leaves Blue's reasoning as it was", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"), attack(3), phase(4, "in_progress"));

    receive(
      text(5, "red", `${PLAN.join("\n")}\n`),
      text(6, "blue", "The p95 is above 300 ms.\n"),
    );
    advance(TICK_MS);
    expect(typed("blue")).toBe("The");
    advance(10 * TICK_MS);

    expect(typed("blue")).toBe("The p95 is above 300 ms.");
    expect(announced("blue")).toBe("Blue : The p95 is above 300 ms.");
    expect(
      terminal("blue").querySelector(`.${terminalStyles.masked}`),
    ).toBeNull();
    expectReasoningHidden();
  });

  it("shows it whole and at once when the round is over, out of a blur", async () => {
    await openLive();
    connect();
    receive(
      opened(1),
      phase(2, "attack"),
      text(3, "red", `${PLAN.join("\n")}\n`),
      attack(4),
      phase(5, "in_progress"),
      text(6, "red", LAST_WORDS),
    );
    advance(20 * TICK_MS);
    expectReasoningHidden();

    receive(finished(30));

    // In the render that ends the round: nothing is typed again.
    expect(pastLines("red")).toEqual(PLAN);
    expect(typed("red")).toBe(LAST_WORDS);
    expect(maskedLine()).toBeNull();
    expect(terminal("red").querySelector(".ca-caret")).toBeNull();
    // Out of the blur of the attack (§5), with it.
    expect(terminal("red")).toHaveClass(terminalStyles.revealed);
    expect(
      card("red").getByText("attaque", { selector: "dt" }).nextElementSibling,
    ).toHaveClass(terminalStyles.revealed);
    // Its last words are announced, as Blue's are at the end of a round.
    expect(announced("red")).toBe(`Red : ${LAST_WORDS}`);

    advance(20 * TICK_MS);
    expect(pastLines("red")).toEqual(PLAN);
    expect(typed("red")).toBe(LAST_WORDS);
  });

  it("masks it again in the next round", async () => {
    await openLive();
    connect();
    receive(opened(1), text(2, "red", "Round 7 is over.\n"));
    receive(finished(3));
    expect(typed("red")).toBe("Round 7 is over.");

    receive(
      opened(4, ROUND_8, 8),
      text(5, "red", `${PLAN.join("\n")}\n`, { roundId: ROUND_8 }),
    );
    advance(20 * TICK_MS);

    expect(maskedLine()).not.toBeNull();
    expect(terminal("red")).not.toHaveClass(terminalStyles.revealed);
    expect(terminal("red")).not.toHaveTextContent("Round 7 is over.");
    expectReasoningHidden();
  });

  it("does the same under reduced motion, where nothing is typed", async () => {
    fakeReducedMotion(true);
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"));

    receive(
      text(3, "red", `${PLAN.join("\n")}\n`),
      text(4, "blue", "All green."),
    );

    expect(typed("blue")).toBe("All green.");
    expect(maskedLine()).not.toBeNull();
    expectReasoningHidden();

    receive(finished(5));

    expect(pastLines("red")).toEqual([PLAN[0]]);
    expect(typed("red")).toBe(PLAN[1]);
  });

  it("masks Red's reasoning in the sample round too", async () => {
    renderApp("/live?demo=1");
    await screen.findByRole("heading", { level: 1, name: "En direct" });
    await act(async () => {});
    expect(await screen.findByText("Manche 07")).toBeInTheDocument();

    // Both sides wrote when the sample round opened.
    const live = liveStore.getState();
    expect(selectAgentText(selectCurrentRoundId(live), "red")(live)).toContain(
      SAMPLE_START,
    );
    expect(document.body.innerHTML).not.toContain(SAMPLE_START);
    expect(maskedLine()).not.toBeNull();
    expect(
      within(terminal("blue")).getByText(
        "All green. I am watching the p95 and the errors.",
      ),
    ).toBeInTheDocument();
  });

  it("reveals it when the sample round is over, and masks the next one", () => {
    vi.useFakeTimers({ now: Date.UTC(2026, 11, 7, 14, 45, 0) });
    render(
      <MemoryRouter initialEntries={["/live?demo=1"]}>
        <AgentCard side="red" />
      </MemoryRouter>,
    );
    let stop: () => void = () => {};
    act(() => {
      stop = playSampleMatch(liveStore);
    });

    advance(SAMPLE_ROUND_MS - 1000);
    expect(maskedLine()).not.toBeNull();
    expect(document.body.innerHTML).not.toContain(SAMPLE_START);

    advance(1000);
    expect(pastLines("red")).toEqual([
      SAMPLE_START,
      "Choice made. Attack sent, content hidden until the end.",
      "Impact visible: the p95 is above 600 ms. Watching.",
    ]);
    expect(typed("red")).toBe("Blue found it. Preparing the next round.");

    advance(SAMPLE_PAUSE_MS);
    expect(maskedLine()).not.toBeNull();
    expect(document.body.innerHTML).not.toContain(SAMPLE_START);
    act(() => stop());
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
    expect(stateOf("blue")).toBe("Enquête · 1 recherche");

    // The time ran out: Red wins (fixtures).
    receive(finished(7));

    expect(stateOf("red")).toBe("Manche gagnée");
    expect(stateOf("blue")).toBe("Manche perdue");
    expect(
      cardOf("red").querySelector(`.${cardStyles.success}`),
    ).not.toBeNull();
    expect(document.querySelectorAll(".ca-caret")).toHaveLength(0);
    // Its last words, never ended by a line break, are announced now.
    expect(announced("blue")).toBe("Blue : Still looking");
    expect(typed("blue")).toBe("Still looking");
  });

  it("says the side wrote nothing when that is the case", async () => {
    await openLive();
    connect();

    receive(opened(1), finished(2));

    for (const side of ["red", "blue"] as const) {
      expect(
        within(terminal(side)).getByText("Aucun raisonnement reçu."),
      ).toBeInTheDocument();
    }
    expect(terminal("red")).not.toHaveClass(terminalStyles.revealed);
  });
});

describe("AgentCard, the state line", () => {
  it("follows Blue from its first words to the return to green", async () => {
    await openLive();
    connect();

    receive(opened(1));
    expect(stateOf("blue")).toBe("Pas encore démarré");

    receive(text(2, "blue", "All green.\n"));
    expect(stateOf("blue")).toBe("Surveille");

    receive(phase(3, "attack"), attack(4), phase(5, "in_progress"));
    expect(stateOf("blue")).toBe("Surveille");

    // A refused call is not a search.
    receive(toolCall(6, "call-6", "blue", true));
    expect(stateOf("blue")).toBe("Surveille");

    receive(toolCall(7, "call-7"), blueCall(8, "promql"));
    expect(stateOf("blue")).toBe("Enquête · 2 recherches");

    receive(blueCall(9, "declare"));
    expect(stateOf("blue")).toBe("Répare");

    receive(phase(10, "recovering"));
    expect(stateOf("blue")).toBe("Attend le retour au vert");
  });

  it("follows Red from its turn to the result", async () => {
    await openLive();
    connect();

    receive(opened(1));
    expect(stateOf("red")).toBe("Attend son tour");

    receive(text(2, "red", "Reading the history."));
    expect(stateOf("red")).toBe("Réfléchit…");
    const dot = cardOf("red").querySelector(`.${cardStyles.dot}`);
    expect(dot).toHaveClass(cardStyles.red, "ca-live");

    advance(WRITING_QUIET_MS);
    // What it wrote stays masked (see "AgentCard, Red's reasoning").
    expect(cardOf("red")).not.toHaveTextContent("Reading the history.");
    expect(stateOf("red")).toBe("Attend son tour");
    expect(dot).toHaveClass(cardStyles.muted);
    expect(dot).not.toHaveClass("ca-live");

    receive(phase(3, "attack"));
    expect(stateOf("red")).toBe("Réfléchit…");

    receive(attack(4), phase(5, "in_progress"));
    expect(stateOf("red")).toBe("Observe l'impact");

    receive(phase(6, "recovering"));
    expect(stateOf("red")).toBe("Attend le résultat");
  });

  it("ignores the connection to the referee during the sample round", async () => {
    renderApp("/live?demo=1");
    await screen.findByRole("heading", { level: 1, name: "En direct" });
    await act(async () => {});

    act(() => FakeEventSource.latest.failWithHttpError());

    expect(await screen.findByText("Manche 07")).toBeInTheDocument();
    expect(stateOf("red")).not.toBe("Déconnecté");
    expect(stateOf("blue")).not.toBe("Déconnecté");
    expect(stateOf("blue")).toBe("Surveille");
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

    expect(stat("blue", "Tokens en entrée")).toHaveTextContent("3 020");
    expect(stat("blue", "Tokens en entrée")).toHaveAttribute(
      "title",
      "2\u202f000 nouveaux, 20 écrits dans le cache de prompt, 1\u202f000 lus depuis ce cache",
    );
    expect(stat("blue", "Tokens en sortie")).toHaveTextContent("200");
    expect(stat("blue", "Appels d'outils")).toHaveTextContent("4 · 1 refusé");
    expect(stat("blue", "Actions")).toHaveTextContent(/^1$/);

    expect(stat("red", "Tokens en entrée")).toHaveTextContent("1 510");
    expect(stat("red", "Tokens en sortie")).toHaveTextContent("100");
    expect(stat("red", "Attaques")).toHaveTextContent(/^0$/);
    expect(stat("red", "Réflexion")).toHaveTextContent("2,0 s");

    expect(card("red").getByText("claude-red")).toHaveTextContent(
      "Modèle : claude-red",
    );
    expect(card("blue").getByText("claude-blue")).toHaveTextContent(
      "Modèle : claude-blue",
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
      screen.getByText("Appels d'outils", { selector: "dt" })
        .nextElementSibling,
    ).toHaveTextContent("3 / 30 · 1 refusé");
    expect(
      screen.getByText("Actions", { selector: "dt" }).nextElementSibling,
    ).toHaveTextContent("1 / 4");
  });

  it("shows zeros, not dashes, once a round is open", async () => {
    await openLive();
    connect();

    receive(opened(1));

    expect(stat("blue", "Tokens en entrée")).toHaveTextContent(/^0$/);
    expect(stat("blue", "Appels d'outils")).toHaveTextContent(/^0$/);
    expect(stat("red", "Réflexion")).toHaveTextContent("0,0 s");
    expect(costOf("red")).toHaveTextContent(/^0,00\s\$$/);
    expect(costOf("blue")).toHaveTextContent(/^0,00\s\$$/);
  });
});

describe("AgentCard, the cost of the round", () => {
  it("shows what each side's model calls cost, marked as an estimate", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      pricedUsage(2, "red", 120_000),
      pricedUsage(3, "blue", 250_000),
      pricedUsage(4, "blue", 170_000),
    );

    expect(costOf("red")).toHaveTextContent(/^0,12\s\$$/);
    expect(costOf("blue")).toHaveTextContent(/^0,42\s\$$/);
    expect(costOf("blue")).toHaveClass("tabular-nums");
    for (const side of ["red", "blue"] as const) {
      const badge = within(costTerm(side)).getByText("Estimation");
      expect(badge.className).toMatch(/amber/);
    }
  });

  it("is read as one phrase: the side, an estimated cost, the amount", async () => {
    await openLive();
    connect();

    receive(opened(1), pricedUsage(2, "red", 420_000));

    expect(heard("red")).toBe("Red, coût estimé de cette manche, 0,42\u00a0$");
    expect(heard("blue")).toBe(
      "Blue, coût estimé de cette manche, 0,00\u00a0$",
    );
  });

  it("moves with every call of its side, as the stream delivers them", async () => {
    await openLive();
    connect();
    receive(opened(1));

    receive(pricedUsage(2, "blue", 250_000));
    expect(costOf("blue")).toHaveTextContent(/^0,25\s\$$/);

    receive(pricedUsage(3, "blue", 170_000), text(4, "blue", "Still slow."));
    expect(costOf("blue")).toHaveTextContent(/^0,42\s\$$/);
    expect(costOf("red")).toHaveTextContent(/^0,00\s\$$/);
  });

  it("starts again from $0.00 in the next round, and counts late reports in their own", async () => {
    await openLive();
    connect();
    receive(
      opened(1),
      pricedUsage(2, "red", 120_000),
      pricedUsage(3, "blue", 420_000),
      finished(4),
    );
    // The round is over: its cost stays until the next one opens.
    expect(costOf("blue")).toHaveTextContent(/^0,42\s\$$/);

    receive(opened(5, ROUND_8, 8));
    expect(costOf("red")).toHaveTextContent(/^0,00\s\$$/);
    expect(costOf("blue")).toHaveTextContent(/^0,00\s\$$/);

    // A call made for round 7, reported once round 8 is under way.
    receive(pricedUsage(6, "blue", 30_000, ROUND_7, { roundId: ROUND_8 }));
    expect(costOf("blue")).toHaveTextContent(/^0,00\s\$$/);

    receive(pricedUsage(7, "blue", 9000, ROUND_8));
    expect(costOf("blue")).toHaveTextContent(/^0,01\s\$$/);
  });

  it("rounds to the cent as every amount, and never shows a cost as $0.00", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      pricedUsage(2, "red", 4999),
      pricedUsage(3, "blue", 5000),
    );
    expect(costOf("red")).toHaveTextContent(/^<0,01\s\$$/);
    expect(costOf("blue")).toHaveTextContent(/^0,01\s\$$/);

    receive(pricedUsage(4, "blue", 1_234_560));
    expect(costOf("blue")).toHaveTextContent(/^1,24\s\$$/);
  });

  it("shows Red's cost while its reasoning is masked: it is no secret", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      phase(2, "attack"),
      pricedUsage(3, "red", 120_000),
      text(4, "red", "Choice: network_latency on notifier, 600 ms.\n"),
    );

    expect(costOf("red")).toHaveTextContent(/^0,12\s\$$/);
    expect(cardOf("red")).not.toHaveTextContent("network_latency");
  });

  it("plays in the sample round, and starts over with the next one", () => {
    vi.useFakeTimers({ now: Date.UTC(2026, 11, 7, 14, 45, 0) });
    render(
      <MemoryRouter initialEntries={["/live?demo=1"]}>
        <AgentCard side="red" />
        <AgentCard side="blue" />
      </MemoryRouter>,
    );
    let stop: () => void = () => {};
    act(() => {
      stop = playSampleMatch(liveStore);
    });
    expect(costOf("red")).toHaveTextContent(/^0,00\s\$$/);
    expect(costOf("blue")).toHaveTextContent(/^0,00\s\$$/);

    // Blue's first call, one second in (demo/sampleRound.ts).
    advance(1000);
    expect(costOf("blue")).toHaveTextContent(/^0,01\s\$$/);
    expect(costOf("red")).toHaveTextContent(/^0,00\s\$$/);

    // Every call of the round is in.
    advance(SAMPLE_ROUND_MS - 1000);
    expect(costOf("red")).toHaveTextContent(/^0,03\s\$$/);
    expect(costOf("blue")).toHaveTextContent(/^0,07\s\$$/);
    expect(heard("blue")).toBe(
      "Blue, coût estimé de cette manche, 0,07\u00a0$",
    );

    advance(SAMPLE_PAUSE_MS);
    expect(costOf("red")).toHaveTextContent(/^0,00\s\$$/);
    expect(costOf("blue")).toHaveTextContent(/^0,00\s\$$/);
    act(() => stop());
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
    // A call of Blue's model moves Blue's tokens and cost only.
    receive(usage(6, "blue"));
    expect(renders.red).not.toHaveBeenCalled();
  });

  it("does not render Red's card for the text it masks", () => {
    vi.useFakeTimers();
    const renders = { red: vi.fn(), blue: vi.fn() };
    renderCards(renders);
    connect();
    receive(opened(1), phase(2, "attack"));
    renders.red.mockClear();
    renders.blue.mockClear();

    for (let seq = 3; seq < 13; seq += 1) {
      receive(text(seq, "red", `Line ${seq} of the plan.\n`));
      advance(TICK_MS);
    }

    // Once, when Red starts writing (its state line and the masked line);
    // nothing is typed, so nothing renders per piece of text or per tick.
    expect(renders.red).toHaveBeenCalledTimes(1);
    expect(renders.blue).not.toHaveBeenCalled();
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

describe("AgentCard, the model of the side", () => {
  const swapping: Tournament = {
    id: TOURNAMENT,
    config: {
      name: null,
      series: null,
      red: {
        kind: "ai",
        model: "claude-sonnet-5-5",
        connection: "api_credits",
      },
      blue: { kind: "ai", model: "claude-opus-5-5", connection: "api_credits" },
      rounds: 10,
      max_round_duration_ms: 600_000,
      blue_budget: { tool_calls: 30, actions: 4 },
      faults: ["pod_kill"],
      alternate_roles: true,
    },
    status: "running",
    created_at: "2026-12-07T14:40:00Z",
    ended_at: null,
    stop_reason: null,
  };

  function renderCards(tournament: Tournament | null) {
    render(
      <MemoryRouter initialEntries={["/live"]}>
        <AgentCard side="red" tournament={tournament} />
        <AgentCard side="blue" tournament={tournament} />
      </MemoryRouter>,
    );
  }

  const MODEL = {
    ...messages.live.agents.model,
    empty: messages.live.agents.empty,
  };
  const LABEL = `${MODEL.label}${messages.punctuation.colon}`;
  const SWAPPED = MODEL.swapped;

  const modelLine = (side: Side) =>
    cardOf(side).querySelector(`.${cardStyles.model}`)?.textContent;

  it("names the model the tournament gives each side in the round, swapped in an even round", () => {
    renderCards(swapping);

    receive(opened(1, ROUND_7, 7));
    expect(modelLine("red")).toBe(`${LABEL}claude-sonnet-5-5`);
    expect(modelLine("blue")).toBe(`${LABEL}claude-opus-5-5`);

    receive(opened(2, ROUND_8, 8));
    expect(modelLine("red")).toBe(`${LABEL}claude-opus-5-5 · ${SWAPPED}`);
    expect(modelLine("blue")).toBe(`${LABEL}claude-sonnet-5-5 · ${SWAPPED}`);
  });

  it("prefers the model of the side's calls, and knows nothing of another tournament", () => {
    renderCards({ ...swapping, id: "another-tournament" });

    receive(opened(1, ROUND_7, 7));
    expect(modelLine("red")).toBe(`${LABEL}${MODEL.empty}${MODEL.unknown}`);

    receive(usage(2, "red"));
    expect(modelLine("red")).toBe(`${LABEL}claude-red`);
  });
});
