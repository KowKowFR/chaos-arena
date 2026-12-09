import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import {
  ROUND_8,
  clock,
  event,
  finished,
  opened,
  toolCall,
} from "../../../live/fixtures.ts";
import { messages } from "../../../i18n/index.ts";
import { ingest, liveStore, type LiveEvent } from "../../../live/index.ts";
import { MAX_TOOL_CALLS } from "../../../live/state.ts";
import { initialLiveState } from "../../../live/store.ts";
import { renderApp } from "../../../test/renderApp.tsx";
import type {
  DiagnosisOutcome,
  GradedDiagnosis,
  ToolVerdict,
} from "../../../types/index.ts";
import styles from "./BlueSearches.module.css";

// jsdom applies no layout: what is checked here is what the terminal says
// and how it decides to scroll, on a fake scroll geometry. How it looks is
// a manual browser check.

async function openLive(path = "/live") {
  renderApp(path);
  await screen.findByRole("heading", { level: 1, name: "En direct" });
  await act(async () => {});
  vi.useFakeTimers();
}

function connect(): void {
  act(() => FakeEventSource.latest.open());
}

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

function advance(ms: number): void {
  act(() => {
    vi.advanceTimersByTime(ms);
  });
}

type Args = Record<string, string | number | boolean | null>;

/** A call by Blue, identified by its `seq`. */
function call(
  seq: number,
  tool: string,
  args: Args = {},
  verdict: ToolVerdict = { status: "allowed" },
): LiveEvent {
  return event(seq, {
    type: "tool.call",
    data: { id: `call-${seq}`, side: "blue", tool, args, verdict },
  });
}

function refusal(reason: string, message: string): ToolVerdict {
  return { status: "refused", reason, message } as ToolVerdict;
}

/** The result of the call made at `callSeq`. */
function result(
  seq: number,
  callSeq: number,
  output: string,
  fields: { is_error?: boolean; diagnosis?: GradedDiagnosis } = {},
): LiveEvent {
  return event(seq, {
    type: "tool.result",
    data: {
      call_id: `call-${callSeq}`,
      output,
      is_error: fields.is_error ?? false,
      diagnosis: fields.diagnosis ?? null,
    },
  });
}

const block = () =>
  within(screen.getByRole("region", { name: "Recherches de Blue, en direct" }));
const log = () =>
  block().getByRole("log", {
    name: "Appels d'outils de Blue, les plus récents en bas",
  });
const rows = () => within(log()).queryAllByRole("listitem");
const part = (row: HTMLElement, className: string) =>
  row.querySelector(`.${className}`)?.textContent ?? null;
/** Time, tag, command and result of every line, top to bottom. */
const lines = () =>
  rows().map((row) => [
    part(row, styles.time),
    part(row, styles.tag),
    part(row, styles.command),
    part(row, styles.result),
  ]);
const resultOf = (row: HTMLElement) =>
  row.querySelector(`.${styles.result}`) as HTMLElement;
const caret = () => log().querySelector(".ca-caret");
const liveDot = () =>
  screen
    .getByRole("region", { name: "Recherches de Blue, en direct" })
    .querySelector(".ca-live");
const said = () =>
  screen
    .getByRole("region", { name: "Recherches de Blue, en direct" })
    .querySelector("[aria-live='polite']");

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("Blue's searches, with nothing to list", () => {
  it("waits for a round before anything is received", async () => {
    await openLive();

    expect(
      block().getByRole("heading", {
        level: 2,
        name: "Recherches de Blue, en direct",
      }),
    ).toBeInTheDocument();
    expect(block().getByText("via l'arbitre")).toBeInTheDocument();
    expect(log()).toHaveTextContent(
      /^En attente d'une manche\. Les appels d'outils de Blue s'afficheront ici\.$/,
    );
    expect(rows()).toHaveLength(0);
    expect(caret()).not.toBeInTheDocument();
    expect(liveDot()).not.toBeInTheDocument();

    connect();
    expect(log()).toHaveTextContent(/^En attente d'une manche\./);
  });

  it("says Blue has called nothing yet, above the cursor line", async () => {
    await openLive();
    connect();

    // Received one second after the round opened.
    receive(opened(1));

    expect(
      within(log()).getByText("Blue n'a encore appelé aucun outil."),
    ).toBeInTheDocument();
    expect(rows()).toHaveLength(0);
    expect(caret()).toHaveClass(styles.caret);
    expect(caret()?.parentElement).toHaveTextContent(/^00:01$/);
    expect(caret()?.parentElement).toHaveAttribute("aria-hidden", "true");
    expect(liveDot()).toHaveAttribute("aria-hidden", "true");

    // The cursor line follows the round clock.
    advance(4000);
    expect(caret()?.parentElement).toHaveTextContent(/^00:05$/);
  });

  it("says Blue called nothing when the round ended without a call", async () => {
    await openLive();
    connect();

    receive(opened(1), finished(2));

    expect(log()).toHaveTextContent(
      /^Blue n'a appelé aucun outil pendant cette manche\.Manche terminée\.$/,
    );
    expect(caret()).not.toBeInTheDocument();
    expect(liveDot()).not.toBeInTheDocument();
  });

  it("does not list the calls of Red", async () => {
    await openLive();
    connect();

    receive(opened(1), toolCall(2, "red-call", "red"));

    expect(rows()).toHaveLength(0);
    expect(
      within(log()).getByText("Blue n'a encore appelé aucun outil."),
    ).toBeInTheDocument();
  });
});

describe("Blue's searches, one line per call", () => {
  it("lists the calls in the order of the stream, newest at the bottom", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      call(13, "promql", { query: "histogram_quantile(0.95, rate(x[30s]))" }),
      result(14, 13, "gateway 660 ms · tasks 640 ms"),
      call(18, "pods"),
      result(19, 18, "5/5 Running · no restart"),
      call(26, "logs", { service: "tasks", lines: 50 }),
      result(27, 26, "WARN timeout 2000 ms calling notifier (x14)"),
    );

    expect(lines()).toEqual([
      [
        "00:13",
        "promql",
        "histogram_quantile(0.95, rate(x[30s]))",
        "→gateway 660 ms · tasks 640 ms",
      ],
      ["00:18", "k8s", "get pods -n arena", "→5/5 Running · no restart"],
      [
        "00:26",
        "logs",
        "tasks --tail 50",
        "→WARN timeout 2000 ms calling notifier (x14)",
      ],
    ]);
    expect(
      within(log()).queryByText("Blue n'a encore appelé aucun outil."),
    ).not.toBeInTheDocument();
    // The time of a line is the time of the event, on the round clock.
    expect(rows()[0].querySelector("time")).toHaveAttribute(
      "datetime",
      clock(13),
    );
    // The arrow is a drawing: the words carry the result.
    expect(
      resultOf(rows()[0]).querySelector("[aria-hidden]"),
    ).toHaveTextContent("→");
  });

  it("colors the tag by kind and writes the kind in it", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      call(2, "promql", { query: "up" }),
      call(3, "events"),
      call(4, "logs", { service: "tasks" }),
      call(5, "restart", { service: "tasks" }),
      call(6, "declare", { service: "tasks", kind: "pod_kill" }),
      call(7, "exec", { cmd: "id" }, refusal("tool_not_allowed", "no exec")),
    );

    const tags = rows().map((row) => row.querySelector(`.${styles.tag}`));
    expect(tags.map((tag) => tag?.textContent)).toEqual([
      "promql",
      "k8s",
      "logs",
      "action",
      "declare",
      "inconnu",
    ]);
    expect(tags[0]).toHaveClass(styles.promql);
    expect(tags[1]).toHaveClass(styles.k8s);
    expect(tags[2]).toHaveClass(styles.logs);
    expect(tags[3]).toHaveClass(styles.action);
    expect(tags[4]).toHaveClass(styles.declare);
    expect(tags[5]).toHaveClass(styles.unknown);
  });

  it("shows a call as running until its result arrives, then joins them", async () => {
    await openLive();
    connect();
    receive(opened(1), call(2, "pods"), call(3, "events"));

    expect(lines().map((line) => line[3])).toEqual([
      "→en cours…",
      "→en cours…",
    ]);
    const [first, second] = rows();

    // Results are joined by call id, in whatever order they arrive.
    receive(result(4, 3, "no abnormal event"));
    expect(lines().map((line) => line[3])).toEqual([
      "→en cours…",
      "→no abnormal event",
    ]);

    receive(result(5, 2, "5/5 Running"));
    expect(lines().map((line) => line[3])).toEqual([
      "→5/5 Running",
      "→no abnormal event",
    ]);
    // The lines are the same elements: a result fills its line in place.
    expect(rows()).toEqual([first, second]);
  });

  it("says an empty output is empty", async () => {
    await openLive();
    connect();

    receive(opened(1), call(2, "events"), result(3, 2, "\n"));

    expect(lines()[0][3]).toBe("→(aucune sortie)");
  });

  it("shows a result that is an error in red, with the word", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      call(2, "promql", { query: "up" }),
      result(3, 2, "prometheus unreachable", { is_error: true }),
      call(4, "pods"),
      result(5, 4, "5/5 Running"),
    );

    expect(lines()[0][3]).toBe("→erreur : prometheus unreachable");
    expect(resultOf(rows()[0])).toHaveClass(styles.error);
    // An ordinary output is never colored, whatever it says.
    expect(resultOf(rows()[1]).className).toBe(styles.result);
  });

  it("does not color an output by what it contains", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      call(2, "logs", { service: "tasks" }),
      result(3, 2, "ERROR fatal: connection refused, wrong, failed"),
    );

    expect(resultOf(rows()[0]).className).toBe(styles.result);
  });

  it("shows a refused call with the reason and the message of the referee", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      call(
        2,
        "scale",
        { service: "tasks", replicas: 40 },
        refusal("out_of_bounds", "replicas must be between 1 and 5"),
      ),
      call(3, "pods", {}, refusal("call_budget_exhausted", "")),
      call(4, "pods", {}, refusal("quota_of_the_future", "new rule")),
    );

    expect(lines()).toEqual([
      [
        "00:02",
        "action",
        "scale tasks --replicas 40",
        "refusé hors limites : replicas must be between 1 and 5",
      ],
      ["00:03", "k8s", "get pods -n arena", "refusé budget d'appels épuisé"],
      [
        "00:04",
        "k8s",
        "get pods -n arena",
        "refusé quota of the future : new rule",
      ],
    ]);
    const [refused] = rows();
    expect(within(refused).getByText("refusé")).toHaveClass(
      styles.tag,
      styles.refusedTag,
    );
    expect(refused.querySelector(`.${styles.command}`)).toHaveClass(
      styles.notRun,
    );
    // Not an error and not an output: no arrow, no error color.
    expect(resultOf(refused)).not.toHaveClass(styles.error);
    expect(resultOf(refused)).not.toHaveTextContent("→");

    // A refused call never gets a result: it does not wait for one.
    receive(finished(5));
    expect(lines()[0][3]).toMatch(/^refusé hors limites/);
  });

  it.each<[DiagnosisOutcome, number, string, string]>([
    ["correct", 1, "1 tentative restante", styles.correct],
    ["partial", 2, "2 tentatives restantes", styles.partial],
    ["wrong", 0, "plus aucune tentative", styles.wrong],
  ])(
    "shows a diagnosis graded %s with what was declared and the attempts left",
    async (outcome, left, attempts, tone) => {
      await openLive();
      connect();
      const diagnosis = { service: "tasks", kind: "network_latency" } as const;

      receive(
        opened(1),
        call(30, "declare", diagnosis),
        result(31, 30, `${outcome}: as graded by the referee`, {
          diagnosis: {
            diagnosis,
            outcome,
            attempt: 3 - left,
            attempts_left: left,
          },
        }),
      );

      expect(lines()).toEqual([
        [
          "00:30",
          "declare",
          "declare(service=tasks, kind=network_latency)",
          `→${messages.live.searches.grades[outcome]}${messages.punctuation.colon}Latence réseau sur tasks · tentative ${3 - left} · ${attempts}${outcome}: as graded by the referee`,
        ],
      ]);
      expect(resultOf(rows()[0])).toHaveClass(tone);
    },
  );

  it("shows the time as unknown when the start of the round was missed", async () => {
    await openLive();
    connect();

    // The stream was joined after `round.opened`.
    receive(call(40, "pods"));

    const time = rows()[0].querySelector("time");
    expect(time).toHaveTextContent("--:--heure inconnue");
    expect(time?.querySelector("[aria-hidden='true']")).toHaveTextContent(
      "--:--",
    );
    expect(
      within(log()).getByText(
        "Une partie de cette manche n'a pas été reçue : des appels peuvent manquer ici.",
      ),
    ).toBeInTheDocument();
  });
});

describe("Blue's searches, outputs", () => {
  it("shows markup in an output and in a command as text", async () => {
    await openLive();
    connect();
    const markup = '<img src=x onerror="alert(1)"><script>alert(2)</script>';

    receive(
      opened(1),
      call(2, "promql", { query: `up{a="<b>bold</b>"}` }),
      result(3, 2, `${markup}<b>bold</b> &amp; <a href="javascript:x">y</a>`),
    );

    expect(lines()[0][2]).toBe('up{a="<b>bold</b>"}');
    expect(lines()[0][3]).toBe(
      `→${markup}<b>bold</b> &amp; <a href="javascript:x">y</a>`,
    );
    expect(log().querySelector("img, script, b, a")).not.toBeInTheDocument();
    expect(log().innerHTML).toContain("&lt;img src=x");
    expect(log().innerHTML).toContain("&amp;amp;");
  });

  it("shows control and direction characters as escape sequences", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      call(2, "logs", { service: "tasks" }),
      result(3, 2, "ok\u001b[2K\rall green‮"),
    );

    expect(lines()[0][3]).toBe("→ok\\u{1b}[2K\nall green\\u{202e}");
  });

  it("shows the start of a long output and the rest on demand", async () => {
    await openLive();
    connect();
    const output = Array.from(
      { length: 40 },
      (_, index) => `tasks-${index} 1/1 Running`,
    ).join("\n");
    const start = output.split("\n").slice(0, 3).join("\n");

    receive(opened(1), call(2, "pods"), result(3, 2, output));

    const shown = () => rows()[0].querySelector("samp");
    const hidden = (output.length - start.length).toLocaleString("fr-FR");
    const more = within(rows()[0]).getByRole("button", {
      name: `Tout afficher (${hidden} caractères de plus)`,
    });
    expect(shown()).toHaveTextContent(`${start}…`, {
      normalizeWhitespace: false,
    });
    expect(more).toHaveAttribute("aria-expanded", "false");
    expect(more).toHaveAttribute("aria-controls", shown()?.id);

    act(() => more.click());

    expect(shown()).toHaveTextContent(output, { normalizeWhitespace: false });
    const less = within(rows()[0]).getByRole("button", {
      name: "Afficher moins",
    });
    expect(less).toHaveAttribute("aria-expanded", "true");

    act(() => less.click());
    expect(shown()).toHaveTextContent(`${start}…`, {
      normalizeWhitespace: false,
    });
  });

  it("offers nothing to expand on a short output", async () => {
    await openLive();
    connect();

    receive(opened(1), call(2, "pods"), result(3, 2, "5/5 Running"));

    expect(within(log()).queryByRole("button")).not.toBeInTheDocument();
  });
});

describe("Blue's searches, the state of the round", () => {
  it("replaces the cursor line when the stream is disconnected", async () => {
    await openLive();
    connect();
    receive(opened(1), call(2, "pods"), result(3, 2, "5/5 Running"));
    expect(caret()).toBeInTheDocument();

    act(() => FakeEventSource.latest.drop());

    // What was received stays; nothing claims to be live.
    expect(lines()).toEqual([
      ["00:02", "k8s", "get pods -n arena", "→5/5 Running"],
    ]);
    expect(
      within(log()).getByText(
        "Flux déconnecté : rien de nouveau ne s'affiche tant qu'il n'est pas rétabli.",
      ),
    ).toBeInTheDocument();
    expect(caret()).not.toBeInTheDocument();
    expect(liveDot()).not.toBeInTheDocument();
  });

  it("ends the log when the round is over", async () => {
    await openLive();
    connect();
    receive(
      opened(1),
      call(2, "pods"),
      result(3, 2, "5/5 Running"),
      call(4, "logs", { service: "tasks" }),
    );
    expect(lines()[1][3]).toBe("→en cours…");

    receive(finished(5));

    // The call the round ended on never got its result.
    expect(lines().map((line) => line[3])).toEqual([
      "→5/5 Running",
      "→aucun résultat reçu",
    ]);
    expect(within(log()).getByText("Manche terminée.")).toBeInTheDocument();
    expect(caret()).not.toBeInTheDocument();
    expect(liveDot()).not.toBeInTheDocument();
  });

  it("starts over with the next round", async () => {
    await openLive();
    connect();
    receive(opened(1), call(2, "pods"), finished(3));
    expect(rows()).toHaveLength(1);

    receive(
      event(
        4,
        { type: "round.opened", data: { ...roundEight } },
        { roundId: ROUND_8, at: clock(40) },
      ),
    );

    expect(rows()).toHaveLength(0);
    expect(
      within(log()).getByText("Blue n'a encore appelé aucun outil."),
    ).toBeInTheDocument();
    expect(caret()).toBeInTheDocument();
  });

  it("says how many calls are older than the ones it keeps", async () => {
    await openLive();
    connect();
    const calls = Array.from({ length: MAX_TOOL_CALLS + 2 }, (_, index) =>
      call(index + 2, "pods"),
    );

    receive(opened(1), ...calls);

    expect(rows()).toHaveLength(MAX_TOOL_CALLS);
    expect(
      within(log()).getByText("2 appels précédents ne sont pas affichés."),
    ).toBeInTheDocument();
    // The oldest line kept is the third call, the newest is the last one.
    expect(rows()[0].querySelector("time")).toHaveAttribute(
      "datetime",
      clock(4),
    );
    expect(rows().at(-1)?.querySelector("time")).toHaveAttribute(
      "datetime",
      clock(MAX_TOOL_CALLS + 3),
    );
  });

  it("shows the sample round as live without a referee", async () => {
    renderApp("/live?demo=1");
    await screen.findByRole("heading", { level: 1, name: "En direct" });
    await screen.findByText("Manche 07");

    // The connection never opened: the sample round does not need it.
    expect(liveStore.getState().connection.status).not.toBe("open");
    expect(caret()).toBeInTheDocument();
    expect(liveDot()).toBeInTheDocument();
    expect(log()).not.toHaveTextContent("Flux déconnecté");
  });
});

const roundEight = {
  id: ROUND_8,
  tournament_id: "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
  number: 8,
  phase: "open",
  score: { red: 0, blue: 0 },
  winner: null,
  opened_at: clock(40),
  finished_at: null,
} as const;

describe("Blue's searches, scrolling", () => {
  /** A scroll geometry for the log, which jsdom does not compute. */
  function layout(clientHeight: number, scrollHeight: number) {
    const element = log();
    const geometry = { clientHeight, scrollHeight, scrollTop: 0 };
    Object.defineProperties(element, {
      clientHeight: { configurable: true, get: () => geometry.clientHeight },
      scrollHeight: { configurable: true, get: () => geometry.scrollHeight },
      scrollTop: {
        configurable: true,
        get: () => geometry.scrollTop,
        set: (value: number) => {
          geometry.scrollTop = value;
        },
      },
    });
    return {
      geometry,
      /** The reader scrolls the log to `scrollTop`. */
      scrollTo(scrollTop: number) {
        geometry.scrollTop = scrollTop;
        fireEvent.scroll(element);
      },
    };
  }

  const jump = () =>
    block().queryByRole("button", { name: /^Aller au plus récent/ });

  async function openWithCalls() {
    await openLive();
    connect();
    receive(opened(1), call(2, "pods"), result(3, 2, "5/5 Running"));
    return layout(222, 400);
  }

  it("follows the newest line while the reader is at the end", async () => {
    const { geometry } = await openWithCalls();

    geometry.scrollHeight = 460;
    receive(call(4, "events"));
    expect(geometry.scrollTop).toBe(460);

    // A result makes its line taller: the end is followed too.
    geometry.scrollHeight = 520;
    receive(result(5, 4, "no abnormal event"));
    expect(geometry.scrollTop).toBe(520);
    expect(jump()).not.toBeInTheDocument();
  });

  it("still follows when the reader is a few pixels from the end", async () => {
    const { geometry, scrollTo } = await openWithCalls();

    // 400 - 222 = 178 is the end; 160 is 18 px above it.
    scrollTo(160);
    expect(jump()).not.toBeInTheDocument();

    geometry.scrollHeight = 460;
    receive(call(4, "events"));
    expect(geometry.scrollTop).toBe(460);
  });

  it("stays where the reader scrolled up to, whatever arrives", async () => {
    const { geometry, scrollTo } = await openWithCalls();

    scrollTo(40);
    expect(jump()).toHaveTextContent(/^Aller au plus récent$/);

    geometry.scrollHeight = 460;
    receive(call(4, "events"));
    geometry.scrollHeight = 520;
    receive(result(5, 4, "no abnormal event"), call(6, "pods"));

    expect(geometry.scrollTop).toBe(40);
    expect(jump()).toHaveTextContent(/^Aller au plus récent · 2 nouveaux$/);
    // The reader keeps scrolling up there: still not moved.
    scrollTo(20);
    expect(geometry.scrollTop).toBe(20);
    expect(jump()).toHaveTextContent(/^Aller au plus récent · 2 nouveaux$/);
  });

  it("returns to the end with the button, and follows again", async () => {
    const { geometry, scrollTo } = await openWithCalls();
    scrollTo(40);
    geometry.scrollHeight = 460;
    receive(call(4, "events"));

    act(() => jump()?.click());

    expect(geometry.scrollTop).toBe(460);
    expect(jump()).not.toBeInTheDocument();
    // The button is gone: the focus is on the log, not lost.
    expect(log()).toHaveFocus();

    geometry.scrollHeight = 520;
    receive(call(5, "pods"));
    expect(geometry.scrollTop).toBe(520);
  });

  it("follows again once the reader scrolls back to the end", async () => {
    const { geometry, scrollTo } = await openWithCalls();
    scrollTo(40);
    expect(jump()).toBeInTheDocument();

    scrollTo(178);
    expect(jump()).not.toBeInTheDocument();

    geometry.scrollHeight = 460;
    receive(call(4, "events"));
    expect(geometry.scrollTop).toBe(460);
  });

  it("stops following when the reader opens an output to read it", async () => {
    await openLive();
    connect();
    receive(opened(1), call(2, "pods"), result(3, 2, "line\n".repeat(60)));
    const { geometry } = layout(222, 400);
    geometry.scrollTop = 178;

    act(() =>
      within(rows()[0])
        .getByRole("button", { name: /^Tout afficher/ })
        .click(),
    );
    geometry.scrollHeight = 1400;
    receive(call(4, "events"));

    expect(geometry.scrollTop).toBe(178);
    expect(jump()).toHaveTextContent(/^Aller au plus récent · 1 nouveau$/);
  });

  it("follows the next round from its start, wherever the reader was", async () => {
    const { scrollTo } = await openWithCalls();
    scrollTo(40);
    expect(jump()).toBeInTheDocument();

    receive(
      finished(4),
      event(
        5,
        { type: "round.opened", data: { ...roundEight } },
        { roundId: ROUND_8, at: clock(40) },
      ),
    );

    expect(jump()).not.toBeInTheDocument();
  });

  it("can be focused, to be scrolled from the keyboard", async () => {
    await openWithCalls();

    expect(log()).toHaveAttribute("tabindex", "0");
  });
});

describe("Blue's searches, for a screen reader", () => {
  it("is a log that does not read itself", async () => {
    await openLive();
    connect();
    receive(opened(1), call(2, "pods"));

    expect(log()).toHaveAttribute("aria-live", "off");
    expect(within(log()).getByRole("list")).toBeInTheDocument();
    // One polite region in the block, and no second status on the screen.
    expect(said()).toHaveAttribute("aria-atomic", "true");
    expect(screen.getAllByRole("status")).toHaveLength(1);
  });

  it("says one short sentence per call, and nothing of ordinary outputs", async () => {
    await openLive();
    connect();
    receive(opened(1));
    expect(said()).toHaveTextContent(/^$/);

    receive(call(2, "promql", { query: "up" }));
    expect(said()).toHaveTextContent(/^Blue a appelé promql\.$/);

    receive(result(3, 2, "x".repeat(2000)));
    expect(said()).toHaveTextContent(/^Blue a appelé promql\.$/);

    receive(
      call(
        4,
        "scale",
        { service: "tasks", replicas: 40 },
        refusal("out_of_bounds", "replicas must be between 1 and 5"),
      ),
    );
    expect(said()).toHaveTextContent(
      /^L'appel de Blue à scale a été refusé : hors limites\.$/,
    );
  });

  it("says a failure and the grade of a diagnosis", async () => {
    await openLive();
    connect();
    receive(opened(1), call(2, "promql", { query: "up" }));

    receive(result(3, 2, "prometheus unreachable", { is_error: true }));
    expect(said()).toHaveTextContent(/^promql a échoué\.$/);

    const diagnosis = { service: "tasks", kind: "packet_loss" } as const;
    receive(
      call(4, "declare", diagnosis),
      result(5, 4, "partial", {
        diagnosis: {
          diagnosis,
          outcome: "partial",
          attempt: 1,
          attempts_left: 2,
        },
      }),
    );
    expect(said()).toHaveTextContent(
      /^Blue a appelé declare\. Diagnostic noté partiel, 2 tentatives restantes\.$/,
    );
  });

  it("says the same sentence again for the next call to the same tool", async () => {
    await openLive();
    connect();
    receive(opened(1), call(2, "pods"));
    const first = said()?.firstElementChild;

    receive(call(3, "pods"));

    // A new node: a live region only announces what changes.
    expect(said()).toHaveTextContent(/^Blue a appelé pods\.$/);
    expect(said()?.firstElementChild).not.toBe(first);
  });

  it("says nothing of the calls already made when the screen opens", async () => {
    act(() => ingest(liveStore, [opened(1), call(2, "pods"), call(3, "logs")]));

    await openLive();

    expect(rows()).toHaveLength(2);
    expect(said()).toHaveTextContent(/^$/);
  });
});
