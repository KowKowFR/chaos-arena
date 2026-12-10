import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import {
  ROUND_8,
  attack,
  clock,
  event,
  finished,
  opened,
  pricedUsage,
  text,
} from "../../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../../live/index.ts";
import { MAX_TOOL_CALLS } from "../../../live/state.ts";
import { initialLiveState } from "../../../live/store.ts";
import { renderApp } from "../../../test/renderApp.tsx";
import type {
  DiagnosisOutcome,
  GradedDiagnosis,
  Side,
  ToolVerdict,
} from "../../../types/index.ts";
import hidden from "../../../ui/VisuallyHidden.module.css";
import styles from "./Activity.module.css";

// jsdom applies no layout: what is checked here is what the timeline says
// and how it decides to scroll, on a fake scroll geometry. How it looks is
// a manual browser check.

async function openLive(path = "/live?vue=technique") {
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

type Args = Record<string, string | number | boolean | null>;

/** A call by `side` (Blue unless told), identified by its `seq`. */
function call(
  seq: number,
  tool: string,
  args: Args = {},
  verdict: ToolVerdict = { status: "allowed" },
  side: Side = "blue",
): LiveEvent {
  return event(seq, {
    type: "tool.call",
    data: { id: `call-${seq}`, side, tool, args, verdict },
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

function points(seq: number, red: number, blue: number): LiveEvent {
  return event(seq, {
    type: "score.updated",
    data: {
      round: { red, blue },
      tournament: { red: 400 + red, blue: 500 + blue },
    },
  });
}

const CARD = { red: "Red · attaque", blue: "Blue · défense" } as const;
const card = (side: Side = "blue") =>
  within(screen.getByRole("region", { name: CARD[side] }));
const block = card;
const log = (side: Side = "blue") =>
  card(side).getByRole("log", {
    name: `Étapes de ${side === "red" ? "Red" : "Blue"}, les plus récentes en bas`,
  });
const rows = (side: Side = "blue") =>
  within(log(side))
    .queryAllByRole("listitem")
    .filter(
      (row) =>
        row.parentElement?.classList.contains(styles.steps) &&
        !row.classList.contains(styles.thought),
    );
/** The text of an element as seen on screen: without the words for screen readers. */
function visible(element: Element | null): string | null {
  if (element === null) {
    return null;
  }
  const copy = element.cloneNode(true) as Element;
  copy.querySelectorAll(`.${hidden.hidden}`).forEach((node) => node.remove());
  return copy.textContent;
}
const part = (row: HTMLElement, className: string) =>
  visible(row.querySelector(`.${className}`));
/** Time, tag, verdict, command and result of every step, top to bottom. */
const lines = (side: Side = "blue") =>
  rows(side).map((row) => [
    part(row, styles.time),
    part(row, styles.tag),
    part(row, styles.pill),
    part(row, styles.command),
    part(row, styles.result),
  ]);
const resultOf = (row: HTMLElement) =>
  row.querySelector(`.${styles.result}`) as HTMLElement;
const liveDot = (side: Side = "blue") =>
  screen.getByRole("region", { name: CARD[side] }).querySelector(".ca-live");
const said = (side: Side = "blue") =>
  log(side).parentElement?.querySelector("[aria-live='polite']") ?? null;

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("Blue's activity, with nothing to list", () => {
  it("waits for a round before anything is received", async () => {
    await openLive();

    expect(
      block().getByRole("heading", { level: 3, name: "Activité" }),
    ).toBeInTheDocument();
    expect(block().getByText("0 étape")).toBeInTheDocument();
    expect(log()).toHaveTextContent(/^En attente d'une manche\.$/);
    expect(rows()).toHaveLength(0);
    expect(liveDot()).not.toBeInTheDocument();
  });

  it("says Blue has not acted yet, with the live dot", async () => {
    await openLive();
    connect();

    receive(opened(1));

    expect(
      within(log()).getByText("Blue n'a encore rien fait."),
    ).toBeInTheDocument();
    expect(rows()).toHaveLength(0);
    expect(liveDot()).toHaveAttribute("aria-hidden", "true");
  });

  it("says Blue took no step when the round ended without a call", async () => {
    await openLive();
    connect();

    receive(opened(1), finished(2));

    expect(log()).toHaveTextContent(
      /^Blue n'a fait aucune étape pendant cette manche\.Manche terminée\.$/,
    );
    expect(liveDot()).not.toBeInTheDocument();
  });

  it("does not list the calls of Red", async () => {
    await openLive();
    connect();

    receive(opened(1), call(2, "pods", {}, { status: "allowed" }, "red"));

    expect(rows()).toHaveLength(0);
    expect(
      within(log()).getByText("Blue n'a encore rien fait."),
    ).toBeInTheDocument();
  });
});

describe("Blue's activity, one step per call", () => {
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
        "autorisé",
        "histogram_quantile(0.95, rate(x[30s]))",
        "gateway 660 ms · tasks 640 ms",
      ],
      [
        "00:18",
        "k8s",
        "autorisé",
        "get pods -n arena",
        "5/5 Running · no restart",
      ],
      [
        "00:26",
        "logs",
        "autorisé",
        "tasks --tail 50",
        "WARN timeout 2000 ms calling notifier (x14)",
      ],
    ]);
    expect(block().getByText("3 étapes")).toBeInTheDocument();
    // The time of a step is the time of the event, on the round clock.
    expect(rows()[0].querySelector("time")).toHaveAttribute(
      "datetime",
      clock(13),
    );
    // Screen readers hear what each part is.
    expect(rows()[0]).toHaveTextContent(/Commande : \$histogram_quantile/);
    expect(rows()[0]).toHaveTextContent(/Résultat : gateway 660 ms/);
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

    expect(lines().map((line) => [line[2], line[4]])).toEqual([
      ["en cours", "en cours…"],
      ["en cours", "en cours…"],
    ]);
    const [first, second] = rows();

    // Results are joined by call id, in whatever order they arrive.
    receive(result(4, 3, "no abnormal event"));
    expect(lines().map((line) => line[4])).toEqual([
      "en cours…",
      "no abnormal event",
    ]);

    receive(result(5, 2, "5/5 Running"));
    expect(lines().map((line) => [line[2], line[4]])).toEqual([
      ["autorisé", "5/5 Running"],
      ["autorisé", "no abnormal event"],
    ]);
    // The steps are the same elements: a result fills its step in place.
    expect(rows()).toEqual([first, second]);
  });

  it("says an empty output is empty", async () => {
    await openLive();
    connect();

    receive(opened(1), call(2, "events"), result(3, 2, "\n"));

    expect(lines()[0][4]).toBe("(aucune sortie)");
  });

  it("marks a call that failed to run, in red", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      call(2, "promql", { query: "up" }),
      result(3, 2, "prometheus unreachable", { is_error: true }),
      call(4, "logs", { service: "tasks" }),
      result(5, 4, "ERROR fatal: connection refused, wrong, failed"),
    );

    expect(lines()[0].slice(2)).toEqual([
      "échoué",
      "up",
      "prometheus unreachable",
    ]);
    expect(rows()[0].querySelector(`.${styles.pill}`)).toHaveClass(
      styles.refused,
    );
    expect(
      resultOf(rows()[0]).querySelector(`.${styles.failure}`),
    ).not.toBeNull();
    // An ordinary output is never colored, whatever it says.
    expect(resultOf(rows()[1]).querySelector(`.${styles.failure}`)).toBeNull();
    expect(lines()[1][2]).toBe("autorisé");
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
        "refusé",
        "scale tasks --replicas 40",
        "hors limites : replicas must be between 1 and 5",
      ],
      ["00:03", "k8s", "refusé", "get pods -n arena", "budget d'appels épuisé"],
      [
        "00:04",
        "k8s",
        "refusé",
        "get pods -n arena",
        "quota of the future : new rule",
      ],
    ]);
    const [refused] = rows();
    expect(refused.querySelector(`.${styles.command}`)).toHaveClass(
      styles.notRun,
    );

    // A refused call never gets a result: it does not wait for one.
    receive(finished(5));
    expect(lines()[0][2]).toBe("refusé");
  });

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
        "Une partie de cette manche n'a pas été reçue : des étapes peuvent manquer ici.",
      ),
    ).toBeInTheDocument();
  });
});

describe("Blue's activity, why and what it caused", () => {
  it("shows what Blue wrote before a call as its reason", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      text(2, "blue", "\nThe p95 is above 300 ms.\nWhich service is slow?\n"),
      call(3, "promql", { query: "up" }),
      call(4, "pods"),
    );

    const [first, second] = rows();
    expect(part(first, styles.reason)).toBe(
      "The p95 is above 300 ms.\nWhich service is slow?",
    );
    expect(first.querySelector(`.${styles.reason}`)).toHaveTextContent(
      /^Pourquoi : The p95/,
    );
    // Two calls of the same turn: the second has no reason of its own.
    expect(second.querySelector(`.${styles.reason}`)).toBeNull();
  });

  it("shows what Blue writes after its last call as its current thought", async () => {
    await openLive();
    connect();

    receive(opened(1), call(2, "pods"), text(3, "blue", "tasks is waiting."));

    const thought = within(log()).getByText("tasks is waiting.");
    expect(thought.closest("li")).toHaveTextContent(
      /^Réflexiontasks is waiting\.$/,
    );
    expect(thought.closest("li")?.querySelector(".ca-caret")).not.toBeNull();

    // Once it calls a tool, the thought becomes the reason of that call.
    receive(call(4, "logs", { service: "tasks" }));
    expect(part(rows()[1], styles.reason)).toBe("tasks is waiting.");
    expect(within(log()).queryByText("Réflexion")).not.toBeInTheDocument();

    receive(text(5, "blue", "Done."), finished(6));
    expect(within(log()).getByText("Derniers mots")).toBeInTheDocument();
  });

  it("shows the points a call moved and what the thinking behind it cost", async () => {
    await openLive();
    connect();

    receive(
      opened(1),
      points(2, 0, 0),
      pricedUsage(3, "blue", 42_000),
      call(4, "declare", { service: "tasks", kind: "network_latency" }),
      points(5, 5, 20),
      call(6, "pods"),
    );

    const [declared, pods] = rows();
    expect(part(declared, styles.points)).toBe("Blue +20 · Red +5");
    expect(declared.querySelector(`.${styles.points}`)).toHaveTextContent(
      /^Points : Blue \+20/,
    );
    expect(part(declared, styles.cost)).toBe("0,04\u00a0$");
    expect(declared.querySelector(`.${styles.cost}`)).toHaveTextContent(
      /^Coût du modèle depuis l'étape précédente, estimé : 0,04\s\$$/,
    );
    expect(pods.querySelector(`.${styles.points}`)).toBeNull();
    expect(pods.querySelector(`.${styles.cost}`)).toBeNull();
  });

  it.each<[DiagnosisOutcome, string, number, string, string]>([
    ["correct", "correct", 1, "1 tentative restante", styles.allowed],
    ["partial", "partiel", 2, "2 tentatives restantes", styles.partial],
    ["wrong", "faux", 0, "plus aucune tentative", styles.refused],
  ])(
    "shows a declaration graded %s: the claim, the evidence and the grade",
    async (outcome, grade, left, attempts, tone) => {
      await openLive();
      connect();
      const diagnosis = { service: "tasks", kind: "network_latency" } as const;

      receive(
        opened(1),
        call(10, "pods"),
        result(11, 10, "5/5 Running"),
        call(12, "logs", { service: "tasks", lines: 50 }),
        text(13, "blue", "tasks waits on its calls: latency on tasks."),
        call(30, "declare", diagnosis),
      );

      const declared = rows()[2];
      const facts = () =>
        Array.from(declared.querySelectorAll("dt"), (term) => [
          term.textContent,
          visible(term.nextElementSibling),
        ]);
      expect(facts()).toEqual([
        ["Diagnostic déclaré", "Latence réseau sur tasks"],
        ["Indices", "tasks waits on its calls: latency on tasks."],
        ["D'après", "k8s get pods -n arenalogs tasks --tail 50"],
        ["Note", "en attente de l'arbitre"],
      ]);
      expect(lines()[2].slice(1, 4)).toEqual([
        "declare",
        "en cours",
        "declare(service=tasks, kind=network_latency)",
      ]);

      receive(
        result(31, 30, `${outcome}: as graded by the referee`, {
          diagnosis: {
            diagnosis,
            outcome,
            attempt: 3 - left,
            attempts_left: left,
          },
        }),
      );

      expect(facts()[3]).toEqual([
        "Note",
        `${grade} tentative ${3 - left} · ${attempts}`,
      ]);
      expect(declared.querySelector(`dd .${styles.pill}`)).toHaveClass(tone);
    },
  );

  it("bases a declaration on the observations since the previous one", async () => {
    await openLive();
    connect();
    const diagnosis = { service: "tasks", kind: "pod_kill" } as const;

    receive(
      opened(1),
      call(2, "pods"),
      call(3, "declare", diagnosis),
      call(4, "events"),
      call(5, "restart", { service: "tasks" }),
      call(6, "promql", { query: "a" }),
      call(7, "promql", { query: "b" }),
      call(8, "promql", { query: "c" }),
      call(9, "promql", { query: "d" }),
      call(10, "declare", diagnosis),
    );

    const basedOn = (row: HTMLElement) =>
      Array.from(row.querySelectorAll(`.${styles.evidence} li`), (item) =>
        visible(item),
      );
    expect(basedOn(rows()[1])).toEqual(["k8s get pods -n arena"]);
    // Actions are not evidence; four observations are listed, the oldest counted.
    expect(basedOn(rows()[8])).toEqual([
      "promql a",
      "promql b",
      "promql c",
      "promql d",
      "et 1 observation antérieure",
    ]);
  });
});

describe("Blue's activity, outputs", () => {
  it("shows markup in an output and in a command as text", async () => {
    await openLive();
    connect();
    const markup = '<img src=x onerror="alert(1)"><script>alert(2)</script>';

    receive(
      opened(1),
      text(2, "blue", "<b>why</b>"),
      call(3, "promql", { query: `up{a="<b>bold</b>"}` }),
      result(4, 3, `${markup}<b>bold</b> &amp; <a href="javascript:x">y</a>`),
    );

    expect(lines()[0][3]).toBe('up{a="<b>bold</b>"}');
    expect(lines()[0][4]).toBe(
      `${markup}<b>bold</b> &amp; <a href="javascript:x">y</a>`,
    );
    expect(part(rows()[0], styles.reason)).toBe("<b>why</b>");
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
      result(3, 2, "ok\u001b[2K\rall green\u202e"),
    );

    expect(lines()[0][4]).toBe("ok\\u{1b}[2K\nall green\\u{202e}");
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
    const hiddenChars = (output.length - start.length).toLocaleString("fr-FR");
    const more = within(rows()[0]).getByRole("button", {
      name: `Tout afficher (${hiddenChars} caractères de plus)`,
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

describe("Blue's activity, the state of the round", () => {
  it("says so when the stream is disconnected", async () => {
    await openLive();
    connect();
    receive(opened(1), call(2, "pods"), result(3, 2, "5/5 Running"));
    expect(liveDot()).toBeInTheDocument();

    act(() => FakeEventSource.latest.drop());

    // What was received stays; nothing claims to be live.
    expect(lines()).toEqual([
      ["00:02", "k8s", "autorisé", "get pods -n arena", "5/5 Running"],
    ]);
    expect(
      within(log()).getByText(
        "Flux déconnecté : rien de nouveau ne s'affiche tant qu'il n'est pas rétabli.",
      ),
    ).toBeInTheDocument();
    expect(liveDot()).not.toBeInTheDocument();
  });

  it("ends the timeline when the round is over", async () => {
    await openLive();
    connect();
    receive(
      opened(1),
      call(2, "pods"),
      result(3, 2, "5/5 Running"),
      call(4, "logs", { service: "tasks" }),
    );
    expect(lines()[1][4]).toBe("en cours…");

    receive(finished(5));

    // The call the round ended on never got its result.
    expect(lines().map((line) => [line[2], line[4]])).toEqual([
      ["autorisé", "5/5 Running"],
      ["sans résultat", "aucun résultat reçu"],
    ]);
    expect(within(log()).getByText("Manche terminée.")).toBeInTheDocument();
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
      within(log()).getByText("Blue n'a encore rien fait."),
    ).toBeInTheDocument();
  });

  it("says how many steps are older than the ones it keeps", async () => {
    await openLive();
    connect();
    const calls = Array.from({ length: MAX_TOOL_CALLS + 2 }, (_, index) =>
      call(index + 2, "pods"),
    );

    receive(opened(1), ...calls);

    expect(rows()).toHaveLength(MAX_TOOL_CALLS);
    expect(
      within(log()).getByText("2 étapes précédentes ne sont pas affichées."),
    ).toBeInTheDocument();
    expect(rows()[0].querySelector("time")).toHaveAttribute(
      "datetime",
      clock(4),
    );
  });

  it("shows the sample round as live without a referee", async () => {
    renderApp("/live?demo=1&vue=technique");
    await screen.findByRole("heading", { level: 1, name: "En direct" });
    await screen.findByText("Manche 07");

    // The connection never opened: the sample round does not need it.
    expect(liveStore.getState().connection.status).not.toBe("open");
    expect(liveDot()).toBeInTheDocument();
    expect(log()).not.toHaveTextContent("Flux déconnecté");
  });
});

describe("Red's activity, sealed while the round is played", () => {
  const SECRETS = [
    "notifier",
    "network_latency",
    "Latence réseau",
    "Blue missed",
    "target is notifier",
    "pods-of-notifier",
  ];

  function play() {
    receive(
      opened(1),
      text(2, "red", "My target is notifier."),
      pricedUsage(3, "red", 9_000),
      call(4, "logs", { service: "notifier" }, { status: "allowed" }, "red"),
      result(5, 4, "pods-of-notifier"),
      call(6, "pods", {}, refusal("out_of_bounds", "notifier only"), "red"),
    );
    receive(
      attack(7),
      call(8, "promql", { query: "notifier" }, { status: "allowed" }, "red"),
    );
  }

  it("says only that Red observes, and when, with its attack masked", async () => {
    await openLive();
    connect();
    play();

    expect(
      rows("red").map((row) =>
        Array.from(
          row.querySelector(`.${styles.meta}`)?.children ?? [],
          (child) => visible(child),
        ),
      ),
    ).toEqual([
      ["00:04", "Observe le cluster", "terminé"],
      ["00:06", "Observe le cluster", "refusé"],
      ["00:07", "action", "Attaque lancée"],
      ["00:08", "Observe le cluster", "en cours"],
    ]);
    expect(
      within(log("red")).getByText(
        "Commandes, raisons et résultats sont révélés à la fin de la manche.",
      ),
    ).toBeInTheDocument();
    // Red is at work: a masked thought, not its words.
    expect(within(log("red")).getByText("Réflexion")).toBeInTheDocument();
    // The service names are on the traffic map anyway: the card is checked.
    const page = screen.getByRole("region", { name: CARD.red }).outerHTML;
    for (const secret of SECRETS) {
      expect(page).not.toContain(secret);
    }
    expect(said("red")).toHaveTextContent(/^Red a lancé son attaque\.$/);
  });

  it("reveals the commands, reasons and attack when the round is over", async () => {
    await openLive();
    connect();
    play();

    receive(finished(9));

    expect(lines("red").map((line) => line.slice(1, 4))).toEqual([
      ["logs", "autorisé", "notifier"],
      ["k8s", "refusé", "get pods -n arena"],
      ["action", null, "type=network_latency target=notifier intensity=600"],
      ["promql", "sans résultat", "notifier"],
    ]);
    expect(part(rows("red")[0], styles.reason)).toBe("My target is notifier.");
    expect(part(rows("red")[0], styles.cost)).toBe("0,01\u00a0$");
    expect(rows("red")[2]).toHaveTextContent(
      /Latence réseau · notifier.*Blue missed two network faults out of six\./,
    );
    expect(rows("red")[2].querySelector(`.${styles.revealed}`)).not.toBeNull();
    expect(rows("red")[2].querySelector(`.${styles.combined}`)).toBeNull();
  });

  it("reveals both faults of a combined attack when the round is over", async () => {
    await openLive();
    connect();
    receive(
      opened(1),
      attack(2, undefined, {
        kind: "http_error",
        target: "tasks",
        intensity: null,
      }),
    );
    // Masked while the round is played: neither fault is on the card.
    const page = screen.getByRole("region", { name: CARD.red }).outerHTML;
    expect(page).not.toContain("http_error");

    receive(finished(3));

    const commands = Array.from(
      rows("red")[0].querySelectorAll(`.${styles.command}`),
      (command) => command.textContent,
    );
    expect(commands).toEqual([
      "type=network_latency target=notifier intensity=600",
      "type=http_error target=tasks",
    ]);
    expect(part(rows("red")[0], styles.claim)).toBe(
      "Latence réseau · notifier + Réponses en erreur · tasks",
    );
    expect(part(rows("red")[0], styles.combined)).toBe(
      "Attaque combinée : deux pannes à la fois",
    );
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

describe("Blue's activity, scrolling", () => {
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

describe("Blue's activity, for a screen reader", () => {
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
