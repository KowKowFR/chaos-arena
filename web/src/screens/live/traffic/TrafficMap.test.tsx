import { act, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import {
  ROUND_7,
  ROUND_8,
  clock,
  event,
  finished,
  opened,
} from "../../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../../live/index.ts";
import { initialLiveState } from "../../../live/store.ts";
import motionCss from "../../../motion/motion.css?raw";
import {
  fakeIntersectionObserver,
  fakeReducedMotion,
  hidePage,
  showPage,
} from "../../../motion/testing.ts";
import { renderApp } from "../../../test/renderApp.tsx";
import type { Attack, Phase, RoundId, Service } from "../../../types/index.ts";
import css from "./TrafficMap.module.css?raw";
import styles from "./TrafficMap.module.css";

// jsdom applies no layout and runs no animation: these tests check what the
// block renders for each state (elements, classes, attributes, text) and the
// values ported from design/reference/03-live.dc.html. How it looks and
// moves is a manual browser check.

/** Opens the screen in the real shell, then hands the time to the test. */
async function openLive() {
  renderApp("/live?vue=technique");
  await screen.findByRole("heading", { level: 1, name: "En direct" });
  await act(async () => {});
  vi.useFakeTimers();
}

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

function advance(ms: number): void {
  act(() => {
    vi.advanceTimersByTime(ms);
  });
}

type Values = {
  gateway?: number | null;
  tasks?: number | null;
  notifier?: number | null;
  errors?: number | null;
};

const CALM = { gateway: 120, tasks: 98, notifier: 31, errors: 0.002 };

/** A `slo.sample` taken `second` seconds into the round. */
function sample(
  seq: number,
  second: number,
  values: Values = {},
  roundId: RoundId = ROUND_7,
): LiveEvent {
  const { gateway, tasks, notifier, errors } = { ...CALM, ...values };
  return event(
    seq,
    {
      type: "slo.sample",
      data: {
        gateway_error_rate: errors,
        gateway_latency_p95_ms: gateway,
        service_latency_p95_ms: {
          ...(gateway !== null && { gateway }),
          ...(tasks !== null && { tasks }),
          ...(notifier !== null && { notifier }),
        },
      },
    },
    { at: clock(second), roundId },
  );
}

function phase(seq: number, name: Phase, second: number): LiveEvent {
  return event(
    seq,
    { type: "round.phase", data: { phase: name } },
    { at: clock(second) },
  );
}

function attack(
  seq: number,
  second: number,
  data: Partial<Attack> = {},
): LiveEvent {
  return event(
    seq,
    {
      type: "red.attack",
      data: {
        kind: "network_latency",
        target: "tasks",
        intensity: 600,
        justification: "Blue missed two network faults out of six.",
        ...data,
      },
    },
    { at: clock(second) },
  );
}

/** A round with three calm samples: enough for a baseline. */
function calm(): LiveEvent[] {
  return [opened(1), sample(2, 0), sample(3, 2), sample(4, 4)];
}

/** The calm, then Red's attack applied 6 s into the round. */
function attacked(data?: Partial<Attack>): LiveEvent[] {
  return [
    ...calm(),
    phase(5, "attack", 5),
    attack(6, 6, data),
    phase(7, "in_progress", 6),
  ];
}

const block = () =>
  screen.getByRole("region", { name: "Carte du trafic des services" });
const diagram = () => within(block()).getByRole("img");
const note = () => block().querySelector("[data-note]") as HTMLElement;
const announcement = () =>
  block().querySelector("[data-announcement]") as HTMLElement;
const edge = (id: string) =>
  diagram().querySelector(`[data-edge="${id}"]`) as SVGGElement;
const edgeLabel = (id: string) =>
  diagram().querySelector(`[data-edge-label="${id}"]`);
const node = (name: Service) =>
  diagram().querySelector(`[data-service="${name}"]`) as SVGGElement;
const dots = (id: string) => edge(id).querySelectorAll("circle");
const chevrons = () => diagram().querySelectorAll(`.${styles.chevron}`);
const card = (name: Service) =>
  block().querySelector(`[data-card="${name}"]`) as HTMLElement;
const errorRate = () => block().querySelector("[data-errors]") as HTMLElement;

/** Declarations of `selector` in `sheet`. */
function rule(sheet: string, selector: string): string {
  const start = sheet.indexOf(`\n${selector} {`);
  return start === -1 ? "" : sheet.slice(start, sheet.indexOf("}", start));
}

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  showPage();
});

describe("TrafficMap, with nothing to show", () => {
  it("is a card of the screen, named by its title", async () => {
    await openLive();

    expect(
      within(block()).getByRole("heading", {
        level: 2,
        name: "Carte du trafic des services",
      }),
    ).toBeInTheDocument();
    expect(block().tagName).toBe("SECTION");
    expect(within(block()).queryByText("Pas encore construit.")).toBeNull();
  });

  it("draws the services without traffic or numbers when there is no round", async () => {
    await openLive();

    expect(diagram()).toHaveAccessibleName(
      "gateway appelle tasks ; tasks appelle notifier et PostgreSQL. Aucune manche en cours.",
    );
    expect(diagram()).toHaveAttribute("data-flow", "static");
    expect(diagram().querySelectorAll("circle")).toHaveLength(0);
    for (const name of ["gateway", "tasks", "notifier"] as const) {
      expect(node(name)).toHaveAttribute("data-status", "unknown");
      expect(card(name)).toHaveTextContent(
        new RegExp(`^${name} p95–aucune valeur`),
      );
    }
    expect(within(diagram()).getByText("postgres")).toBeInTheDocument();
    expect(edgeLabel("gateway-tasks")).toBeNull();
    expect(edgeLabel("tasks-notifier")).toBeNull();
    expect(errorRate()).toHaveTextContent(/^erreurs –$/);
    expect(note()).toHaveTextContent(/^Aucune manche en cours\.$/);
    expect(announcement()).toHaveTextContent(/^$/);
    // Nothing of the mockup's sample numbers.
    for (const text of ["req/s", "+600 ms", "12 ms", "660", "640"]) {
      expect(block().textContent).not.toContain(text);
    }
  });

  it("waits for the first reading of a round that has none", async () => {
    await openLive();

    receive(opened(1));

    expect(note()).toHaveTextContent(
      /^En attente de la première mesure de la manche\.$/,
    );
    expect(diagram()).toHaveAccessibleName(/Aucune mesure pour l'instant\.$/);
    expect(diagram().querySelectorAll("circle")).toHaveLength(0);
    expect(card("tasks")).toHaveAttribute("data-status", "unknown");
  });

  it("stays as it is while the stream cannot be reached", async () => {
    await openLive();

    act(() => FakeEventSource.latest.failWithHttpError());

    expect(note()).toHaveTextContent(/^Aucune manche en cours\.$/);
    expect(diagram()).toHaveAttribute("data-flow", "static");
  });
});

describe("TrafficMap, as slo.sample events arrive", () => {
  it("shows the p95 of each service from the first sample, without rating it", async () => {
    await openLive();

    receive(opened(1), sample(2, 0));

    expect(card("gateway")).toHaveTextContent(/^gateway p95120 msnon évalué$/);
    expect(card("tasks")).toHaveTextContent(/^tasks p9598 msnon évalué$/);
    expect(card("notifier")).toHaveTextContent(/^notifier p9531 msnon évalué$/);
    expect(errorRate()).toHaveTextContent(/^erreurs 0,2 %$/);
    expect(note()).toHaveTextContent(
      /^Pas encore de référence au calme : les valeurs sont affichées, pas évaluées\.$/,
    );
    // Traffic is reported: the dots flow, in blue, on both calls.
    expect(diagram()).toHaveAttribute("data-flow", "animated");
    expect(dots("gateway-tasks")).toHaveLength(3);
    expect(dots("tasks-notifier")).toHaveLength(2);
  });

  it("rates the services normal once the calm gave a baseline", async () => {
    await openLive();

    receive(...calm());

    for (const name of ["gateway", "tasks", "notifier"] as const) {
      expect(node(name)).toHaveAttribute("data-status", "ok");
      expect(node(name)).not.toHaveClass(styles.slow);
      expect(card(name)).toHaveAttribute("data-status", "ok");
      expect(card(name)).toHaveTextContent(/normal$/);
    }
    expect(edge("gateway-tasks")).toHaveAttribute("data-status", "ok");
    expect(edge("gateway-tasks")).not.toHaveClass(styles.slow);
    expect(edgeLabel("gateway-tasks")).toBeNull();
    expect(note()).toHaveTextContent(
      /^EstimationLent, en rouge : un p95 nettement au-dessus de sa médiane de la phase de calme\.$/,
    );
    expect(diagram()).toHaveAccessibleName(
      [
        "gateway appelle tasks ; tasks appelle notifier et PostgreSQL.",
        "gateway : p95 120 ms, normal.",
        "tasks : p95 98 ms, normal.",
        "notifier : p95 31 ms, normal.",
        "Taux d'erreur de la gateway : 0,2\u00a0%, normal.",
        "PostgreSQL n'a pas de métriques dans ce flux.",
      ].join(" "),
    );
  });

  it("turns a slow service and the call that leads to it red, with the rise of its p95", async () => {
    await openLive();
    receive(...attacked());

    receive(sample(8, 8, { gateway: 660, tasks: 640 }));

    expect(node("tasks")).toHaveAttribute("data-status", "slow");
    expect(node("tasks")).toHaveClass(styles.slow);
    expect(node("gateway")).toHaveClass(styles.slow);
    expect(node("notifier")).not.toHaveClass(styles.slow);

    expect(edge("gateway-tasks")).toHaveAttribute("data-status", "slow");
    expect(edge("gateway-tasks")).toHaveClass(styles.edge, styles.slow);
    expect(edgeLabel("gateway-tasks")).toHaveTextContent(/^\+542 ms$/);
    expect(edgeLabel("gateway-tasks")).toHaveClass(styles.slow);
    // The dots stay, slowed and red by the class of their call.
    expect(dots("gateway-tasks")).toHaveLength(3);

    // notifier answers as before: its call is not blamed.
    expect(edge("tasks-notifier")).toHaveAttribute("data-status", "ok");
    expect(edge("tasks-notifier")).not.toHaveClass(styles.slow);
    expect(edgeLabel("tasks-notifier")).toBeNull();

    expect(card("tasks")).toHaveClass(styles.statSlow);
    expect(card("tasks")).toHaveTextContent(
      /^tasks p95640 mslent \+542 ms au-dessus de sa médiane au calme$/,
    );
    expect(card("gateway")).toHaveTextContent(/660 mslent \+540 ms/);
    expect(card("notifier")).toHaveTextContent(/31 msnormal$/);
    expect(diagram()).toHaveAccessibleName(
      /tasks : p95 640 ms, lent, 542 ms au-dessus de sa médiane au calme\./,
    );
  });

  it("marks the call to notifier when notifier is the slow one", async () => {
    await openLive();
    receive(...attacked());

    receive(sample(8, 8, { notifier: 400 }));

    expect(edge("tasks-notifier")).toHaveClass(styles.slow);
    expect(edgeLabel("tasks-notifier")).toHaveTextContent(/^\+369 ms$/);
    expect(edge("gateway-tasks")).not.toHaveClass(styles.slow);
  });

  it("goes back to normal when the p95 does, not before the exit limit", async () => {
    await openLive();
    receive(...attacked(), sample(8, 8, { tasks: 640 }));

    // Between the two limits (148 and 198 ms): still slow.
    receive(sample(9, 10, { tasks: 170 }));
    expect(edge("gateway-tasks")).toHaveClass(styles.slow);
    expect(edgeLabel("gateway-tasks")).toHaveTextContent(/^\+72 ms$/);

    receive(sample(10, 12, { tasks: 101 }));
    expect(edge("gateway-tasks")).not.toHaveClass(styles.slow);
    expect(edgeLabel("gateway-tasks")).toBeNull();
    expect(node("tasks")).toHaveAttribute("data-status", "ok");
    expect(card("tasks")).toHaveTextContent(/^tasks p95101 msnormal$/);
  });

  it("shows a silent service as such: a dash, a dotted call without dots", async () => {
    await openLive();
    receive(...attacked());

    receive(sample(8, 8, { notifier: null }));

    expect(node("notifier")).toHaveAttribute("data-status", "silent");
    expect(node("notifier")).toHaveClass(styles.silent);
    expect(edge("tasks-notifier")).toHaveClass(styles.silent);
    expect(dots("tasks-notifier")).toHaveLength(0);
    expect(edge("tasks-notifier").querySelector(`.${styles.chevron}`)).not.toBe(
      null,
    );
    expect(edgeLabel("tasks-notifier")).toHaveTextContent(/^aucune donnée$/);
    expect(card("notifier")).toHaveTextContent(
      /^notifier p95–aucune valeurmuet$/,
    );
    expect(diagram()).toHaveAccessibleName(
      /notifier : muet, il ne remonte aucune latence\./,
    );
    // The other call still flows.
    expect(dots("gateway-tasks")).toHaveLength(3);
  });

  it("shows three silent services when a sample has no value at all", async () => {
    await openLive();
    receive(...attacked());

    receive(
      sample(8, 8, {
        gateway: null,
        tasks: null,
        notifier: null,
        errors: null,
      }),
    );

    for (const name of ["gateway", "tasks", "notifier"] as const) {
      expect(node(name)).toHaveClass(styles.silent);
      expect(card(name)).toHaveTextContent(/–aucune valeurmuet$/);
    }
    expect(diagram().querySelectorAll("circle")).toHaveLength(0);
    expect(errorRate()).toHaveTextContent(/^erreurs –$/);
    expect(errorRate()).toHaveAttribute("data-errors", "silent");
  });

  it("turns the gateway red when its error rate is high, whatever its speed", async () => {
    await openLive();
    receive(...attacked());

    receive(sample(8, 8, { gateway: 4, tasks: null, errors: 1 }));

    expect(errorRate()).toHaveTextContent(/^erreurs 100 % · élevé$/);
    expect(errorRate()).toHaveClass(styles.readoutHigh);
    expect(node("gateway")).toHaveAttribute("data-status", "ok");
    expect(node("gateway")).toHaveAttribute("data-errors", "high");
    expect(node("gateway")).toHaveClass(styles.slow);
    expect(diagram()).toHaveAccessibleName(
      /Taux d'erreur de la gateway : 100\u00a0%, élevé, sa médiane au calme était de 0,2\u00a0%\./,
    );
  });

  it("follows the round on screen", async () => {
    await openLive();
    receive(...attacked(), sample(8, 8, { tasks: 640 }), finished(9));

    receive(opened(10, ROUND_8, 8));

    expect(edge("gateway-tasks")).toHaveAttribute("data-status", "unknown");
    expect(card("tasks")).toHaveTextContent(/^tasks p95–aucune valeur/);
    expect(note()).toHaveTextContent(/^En attente de la première mesure/);
  });
});

describe("TrafficMap, for a screen reader", () => {
  it("announces states, not numbers: nothing new while a state holds", async () => {
    await openLive();
    receive(...calm());
    const calmText =
      "gateway : normal. tasks : normal. notifier : normal. Erreurs de la gateway : normal.";
    expect(announcement()).toHaveAttribute("aria-live", "polite");
    expect(announcement()).toHaveTextContent(calmText);
    const said = announcement().querySelector("span")?.firstChild;

    // Numbers move, states do not: the text node is left untouched.
    receive(sample(5, 6, { gateway: 131, tasks: 104 }));
    expect(announcement().querySelector("span")?.firstChild).toBe(said);
    expect(announcement()).toHaveTextContent(calmText);
    expect(card("tasks")).toHaveTextContent(/104 ms/);

    receive(attack(6, 7), sample(7, 8, { tasks: 640 }));
    expect(announcement()).toHaveTextContent(
      "gateway : normal. tasks : lent. notifier : normal. Erreurs de la gateway : normal.",
    );
  });

  it("adds no second status to the screen", async () => {
    await openLive();
    receive(...calm());

    expect(within(block()).queryByRole("status")).toBeNull();
    expect(within(block()).queryAllByRole("region")).toHaveLength(0);
  });
});

describe("TrafficMap, when readings stop", () => {
  it("freezes after 10 s without a new sample and says so", async () => {
    await openLive();
    receive(...attacked(), sample(8, 8, { tasks: 640 }));

    advance(9_999);
    expect(diagram()).toHaveAttribute("data-flow", "animated");

    advance(1);
    expect(diagram()).toHaveAttribute("data-flow", "static");
    expect(diagram().querySelectorAll("circle")).toHaveLength(0);
    expect(chevrons()).toHaveLength(2);
    expect(note()).toHaveTextContent(
      /^Aucune nouvelle mesure depuis 10 s\. Voici la dernière\.$/,
    );
    expect(announcement()).toHaveTextContent(
      /^Aucune nouvelle mesure depuis 10 s\./,
    );
    expect(diagram()).toHaveAccessibleName(
      /Aucune nouvelle mesure depuis 10 secondes ; voici la dernière\. gateway :/,
    );
    // The last state stays readable.
    expect(edge("gateway-tasks")).toHaveClass(styles.slow);
    expect(edgeLabel("gateway-tasks")).toHaveTextContent(/^\+542 ms$/);
    expect(card("tasks")).toHaveTextContent(/640 ms/);
  });

  it("flows again with the next sample", async () => {
    await openLive();
    receive(...calm());
    advance(10_000);
    expect(diagram()).toHaveAttribute("data-flow", "static");

    receive(sample(5, 20));

    expect(diagram()).toHaveAttribute("data-flow", "animated");
    expect(dots("gateway-tasks")).toHaveLength(3);
    expect(note()).toHaveTextContent(/^Estimation/);
  });

  it("does not freeze while samples keep coming", async () => {
    await openLive();
    receive(...calm());

    for (let index = 0; index < 8; index += 1) {
      advance(2_000);
      receive(sample(5 + index, 6 + index * 2));
    }

    expect(diagram()).toHaveAttribute("data-flow", "animated");
  });
});

describe("TrafficMap, Red's attack", () => {
  /** What an attack could be recognized by, the names of services aside. */
  const SECRETS = [
    "network_latency",
    "Latence réseau",
    "pod_kill",
    "Pod tué",
    "600",
    "Blue missed",
    "attaqué",
    "Red",
  ];

  it("shows nothing of the attack while the round is played", async () => {
    await openLive();

    receive(...attacked(), sample(8, 8, { gateway: 660, tasks: 640 }));

    // Everything a person or a screen reader gets from the block.
    const readable = `${block().textContent} ${diagram().getAttribute("aria-label")}`;
    for (const secret of SECRETS) {
      expect(readable).not.toContain(secret);
    }
    expect(diagram().querySelectorAll("[data-attacked]")).toHaveLength(0);
  });

  it("renders the same map whatever the attack, for the same samples", async () => {
    await openLive();
    const round = (data: Partial<Attack>) => [
      ...attacked(data),
      sample(8, 8, { gateway: 660, tasks: 640 }),
      sample(9, 10, { gateway: 662, tasks: 641 }),
    ];

    receive(...round({ kind: "network_latency", target: "tasks" }));
    const first = block().innerHTML;

    act(() => liveStore.setState(initialLiveState(), true));
    receive(
      ...round({ kind: "pod_kill", target: "notifier", intensity: null }),
    );

    expect(block().innerHTML).toBe(first);
  });

  it("marks the attacked service once the round is finished", async () => {
    await openLive();
    receive(...attacked(), sample(8, 8, { gateway: 660, tasks: 640 }));

    receive(finished(9));

    expect(node("tasks")).toHaveAttribute("data-attacked", "true");
    expect(node("tasks")).toHaveTextContent(/^tasksattaqué$/);
    expect(node("gateway")).not.toHaveAttribute("data-attacked");
    expect(node("notifier")).not.toHaveAttribute("data-attacked");
    expect(diagram()).toHaveAccessibleName(
      /Red a attaqué tasks : Latence réseau\.$/,
    );
    // What the samples said is not rewritten by the answer.
    expect(edge("gateway-tasks")).toHaveClass(styles.slow);
    expect(edge("tasks-notifier")).not.toHaveClass(styles.slow);
  });
});

describe("TrafficMap, motion", () => {
  it("animates each dot with the flow class, a third or a half of a period apart", async () => {
    await openLive();
    receive(...calm());

    const phases = (id: string) =>
      Array.from(dots(id), (dot) => {
        expect(dot).toHaveClass("motion-flow", styles.dot);
        return Number(dot.style.getPropertyValue("--flow-phase"));
      });

    expect(phases("gateway-tasks")).toEqual([0, 1 / 3, 2 / 3]);
    expect(phases("tasks-notifier")).toEqual([0, 0.5]);
    // Dots leave from the right edge of the calling box, on the flow line.
    expect(dots("gateway-tasks")[0]).toHaveAttribute("cx", "108");
    expect(dots("tasks-notifier")[0]).toHaveAttribute("cx", "258");
    expect(dots("tasks-notifier")[0]).toHaveAttribute("cy", "70");
    expect(dots("tasks-notifier")[0]).toHaveAttribute("r", "3.5");
    expect(chevrons()).toHaveLength(0);
  });

  it("shows a still picture with the same information under reduced motion", async () => {
    fakeReducedMotion(true);
    await openLive();

    receive(...attacked(), sample(8, 8, { gateway: 660, tasks: 640 }));

    expect(diagram()).toHaveAttribute("data-flow", "static");
    expect(diagram().querySelectorAll("circle")).toHaveLength(0);
    expect(block().querySelector(".motion-flow")).toBeNull();
    // Direction: a chevron on each call. State: class and label, as animated.
    expect(chevrons()).toHaveLength(2);
    expect(edge("gateway-tasks")).toHaveClass(styles.slow);
    expect(edgeLabel("gateway-tasks")).toHaveTextContent(/^\+542 ms$/);
    expect(node("tasks")).toHaveClass(styles.slow);
    expect(card("tasks")).toHaveTextContent(/640 mslent \+542 ms/);
    expect(note()).toHaveTextContent(/^Estimation/);
  });

  it("follows the system setting while the page is open", async () => {
    const motion = fakeReducedMotion(false);
    await openLive();
    receive(...calm());
    expect(diagram()).toHaveAttribute("data-flow", "animated");

    motion.change(true);

    expect(diagram()).toHaveAttribute("data-flow", "static");
  });

  it("pauses the dots while the tab is hidden", async () => {
    await openLive();
    receive(...calm());
    const gate = diagram().parentElement;
    expect(gate).toHaveAttribute("data-motion", "running");

    hidePage();
    expect(gate).toHaveAttribute("data-motion", "paused");

    showPage();
    expect(gate).toHaveAttribute("data-motion", "running");
  });

  it("pauses the dots while the block is off screen", async () => {
    const viewport = fakeIntersectionObserver();
    await openLive();
    receive(...calm());
    const gate = diagram().parentElement as HTMLElement;
    expect(gate).toHaveAttribute("data-motion", "paused");

    viewport.show(gate);
    expect(gate).toHaveAttribute("data-motion", "running");

    viewport.hide(gate);
    expect(gate).toHaveAttribute("data-motion", "paused");
  });
});

describe("TrafficMap against the mockup and DESIGN.md §5", () => {
  it("draws the geometry of the mockup", async () => {
    await openLive();

    expect(diagram()).toHaveAttribute("viewBox", "0 0 420 180");
    const boxes = Array.from(diagram().querySelectorAll("rect"), (rect) =>
      ["x", "y", "width", "height", "rx"].map((name) =>
        rect.getAttribute(name),
      ),
    );
    expect(boxes).toEqual([
      ["12", "48", "96", "44", "10"],
      ["162", "48", "96", "44", "10"],
      ["312", "48", "96", "44", "10"],
      ["162", "128", "96", "40", "10"],
    ]);
    const lines = Array.from(diagram().querySelectorAll("line"), (line) =>
      ["x1", "y1", "x2", "y2"].map((name) => line.getAttribute(name)),
    );
    expect(lines).toEqual([
      ["210", "92", "210", "128"],
      ["108", "70", "162", "70"],
      ["258", "70", "312", "70"],
    ]);
    const names = Array.from(diagram().querySelectorAll("text"), (text) => [
      text.textContent,
      text.getAttribute("x"),
      text.getAttribute("y"),
    ]);
    expect(names).toEqual([
      ["gateway", "60", "75"],
      ["tasks", "210", "75"],
      ["notifier", "360", "75"],
      ["postgres", "210", "153"],
    ]);
  });

  it("puts the label of a call above its middle", async () => {
    await openLive();
    receive(...attacked(), sample(8, 8, { tasks: 640, notifier: 400 }));

    expect(edgeLabel("gateway-tasks")).toHaveAttribute("x", "135");
    expect(edgeLabel("tasks-notifier")).toHaveAttribute("x", "285");
    expect(edgeLabel("tasks-notifier")).toHaveAttribute("y", "58");
  });

  it("flow dots: ca-flow, 1.1 s, linear, endless; 3.4 s on a slow call", () => {
    const flow = rule(motionCss, ".motion-flow");

    expect(flow).toContain("ca-flow var(--flow-duration, 1.1s) linear");
    expect(flow).toContain(
      "calc(var(--flow-duration, 1.1s) * var(--flow-phase, 0))",
    );
    expect(flow).toContain("infinite");
    expect(rule(css, ".edge.slow")).toContain("--flow-duration: 3.4s");
  });

  it("slow call: red dashed stroke and red dots; normal: border line, blue dots", () => {
    expect(rule(css, ".line")).toContain("stroke: var(--bd)");
    expect(rule(css, ".line")).toContain("stroke-width: 2");
    expect(rule(css, ".dot")).toContain("fill: var(--bl)");
    expect(rule(css, ".edge.slow .line")).toContain("stroke: var(--re)");
    expect(rule(css, ".edge.slow .line")).toContain("stroke-dasharray: 4 4");
    expect(rule(css, ".edge.slow .dot")).toContain("fill: var(--re)");
    expect(rule(css, ".node.slow .box")).toContain("stroke: var(--re)");
    expect(rule(css, ".edgeLabel.slow")).toContain("fill: var(--re)");
  });

  it("a silent call or service differs by its stroke pattern, not by color alone", () => {
    expect(rule(css, ".edge.silent .line")).toContain("stroke-dasharray: 1 6");
    expect(rule(css, ".node.silent .box")).toContain("stroke-dasharray: 4 4");
  });

  it("text: Geist Mono 13 px for services, 12 px muted for postgres, 11 px labels", () => {
    for (const selector of [".name", ".database", ".edgeLabel", ".mark"]) {
      expect(rule(css, selector)).toContain("font-family: var(--font-mono)");
    }
    expect(rule(css, ".name")).toContain("font-size: 13px");
    expect(rule(css, ".name")).toContain("fill: var(--tx)");
    expect(rule(css, ".database")).toContain("font-size: 12px");
    expect(rule(css, ".database")).toContain("fill: var(--mu)");
    expect(rule(css, ".edgeLabel")).toContain("font-size: 11px");
  });

  it("card: padding 18 x 20, title 15 px / 500, readout mono 12 px muted", () => {
    expect(rule(css, ".block")).toContain("padding: 18px 20px");
    expect(rule(css, ".title")).toContain("font-size: 15px");
    expect(rule(css, ".title")).toContain("font-weight: 500");
    expect(rule(css, ".readout")).toContain("font-family: var(--font-mono)");
    expect(rule(css, ".readout")).toContain("font-size: 12px");
    expect(rule(css, ".readout")).toContain("color: var(--mu)");
    expect(rule(css, ".map")).toContain("margin: 16px auto 0");
  });

  it("small cards: three equal columns 8 px apart, tabular numbers, one line each", () => {
    expect(rule(css, ".cards")).toContain(
      "grid-template-columns: repeat(3, minmax(0, 1fr))",
    );
    expect(rule(css, ".cards")).toContain("gap: 8px");
    expect(rule(css, ".stat")).toContain("padding: 10px 12px");
    expect(rule(css, ".stat")).toContain("border-radius: 10px");
    expect(rule(css, ".stat")).toContain("background: var(--sf2)");
    expect(rule(css, ".statName")).toContain("font-size: 11.5px");
    expect(rule(css, ".statValue")).toContain("font-size: 15px");
    expect(rule(css, ".statValue")).toContain(
      "font-variant-numeric: tabular-nums",
    );
    expect(rule(css, ".statValue")).toContain("white-space: nowrap");
    expect(rule(css, ".statStatus")).toContain("white-space: nowrap");
  });

  it("keeps every line of a card in every state, so a sample moves nothing", async () => {
    await openLive();
    const lines = () =>
      Array.from(card("notifier").children, (child) => child.tagName);

    expect(lines()).toEqual(["DT", "DD", "DD"]);
    receive(...attacked(), sample(8, 8, { notifier: 400 }));
    expect(lines()).toEqual(["DT", "DD", "DD"]);
    receive(sample(9, 10, { notifier: null }));
    expect(lines()).toEqual(["DT", "DD", "DD"]);
    expect(rule(css, ".note")).toContain("min-height: 2.6em");
  });
});
