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
async function openLive(path = "/live?vue=technique") {
  renderApp(path);
  await screen.findByRole("heading", { level: 1, name: "En direct" });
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
const timeline = () =>
  screen.getByRole("list", { name: "Phases de la manche" });
/** What each segment of the timeline says, in order. */
const segments = () =>
  within(timeline())
    .getAllByRole("listitem")
    .map((item) => item.textContent);
const currentSegment = () =>
  within(timeline())
    .getAllByRole("listitem")
    .filter((item) => item.getAttribute("aria-current") === "step");
const roundClock = () =>
  screen.getByRole("timer", { name: "Chrono de la manche" });
const strip = () => screen.getByRole("region", { name: /^Manches/ });
const cells = () =>
  within(strip())
    .getAllByRole("listitem")
    .map((item) => item.textContent);
const card = (name: string) => within(screen.getByRole("region", { name }));

/** The 3D fight, beside the usage card, above the agent cards. */
const ARENA = "Le combat";

const BLOCKS = [
  ARENA,
  "Consommation Claude",
  "Red · attaque",
  "Blue · défense",
  "Latence p95 · gateway",
  "Carte du trafic des services",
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
      "Connexion…Ouverture du flux de l'arbitre.",
    );
    expect(
      screen.getByText("Aucune manche pour l'instant"),
    ).toBeInTheDocument();
    expect(roundClock()).toHaveTextContent("--:--");
    expect(roundClock()).toHaveTextContent("pas démarrée");
    expect(timeline()).toHaveAccessibleDescription("Aucune manche en cours.");
    expect(segments()).toEqual([
      "Calme, pas encore atteinte",
      "Attaque, pas encore atteinte",
      "Détection, pas encore atteinte",
      "Réparation, pas encore atteinte",
      "Retour au vert, pas encore atteinte",
      "Révélation, pas encore atteinte",
    ]);
    expect(currentSegment()).toHaveLength(0);
    expect(
      within(strip()).getByText("Aucune manche jouée pour l'instant."),
    ).toBeVisible();
    expect(within(strip()).queryByRole("listitem")).not.toBeInTheDocument();
    expect(screen.queryByText("Le corrigé de Red")).not.toBeInTheDocument();
    expect(
      card("Red · attaque").getByText("pas encore de score"),
    ).toBeInTheDocument();
    expect(
      card("Blue · défense").getByText("pas encore de score"),
    ).toBeInTheDocument();
    // Nothing of the mockup's sample round.
    const content = screen.getByRole("main").textContent;
    for (const sample of ["Manche 07", "538", "412", "/ 20", "sur 10:00"]) {
      expect(content).not.toContain(sample);
    }
    expect(page().queryByText("Données d'exemple")).not.toBeInTheDocument();
  });

  it("waits for a round once connected", async () => {
    await openLive();

    connect();

    expect(status()).toHaveTextContent(
      "En attenteConnecté. Aucune manche n'a encore été ouverte.",
    );
    expect(
      screen.getByText("Aucune manche pour l'instant"),
    ).toBeInTheDocument();
  });

  it("says so when the referee cannot be reached", async () => {
    await openLive();

    act(() => FakeEventSource.latest.failWithHttpError());

    expect(status()).toHaveTextContent(
      /^Reconnexion…Pas de connexion à l'arbitre\. Nouvelle tentative en cours\.$/,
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

    expect(screen.getByText("Manche 07")).toBeInTheDocument();
    expect(status()).toHaveTextContent(/^En direct$/);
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
      "Phase en cours : Calme, 1 sur 6.",
    );
    expect(segments()[0]).toBe("Calme, phase en cours");
    expect(currentSegment()).toHaveLength(1);
    expect(currentSegment()[0]).toHaveClass(timelineStyles.current);

    receive(phase(2, "attack"));
    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Attaque, 2 sur 6.",
    );
    expect(segments().slice(0, 3)).toEqual([
      "Calme, terminée",
      "Attaque, phase en cours",
      "Détection, pas encore atteinte",
    ]);
    expect(within(timeline()).getAllByRole("listitem")[0]).toHaveClass(
      timelineStyles.done,
    );

    receive(attack(3), phase(4, "in_progress"));
    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Détection, 3 sur 6.",
    );

    receive(phase(20, "recovering"));
    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Retour au vert, 5 sur 6.",
    );
    expect(segments()[3]).toBe("Réparation, terminée");

    receive(finished(30));
    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Révélation, 6 sur 6.",
    );
    expect(segments()).toEqual([
      "Calme, terminée",
      "Attaque, terminée",
      "Détection, terminée",
      "Réparation, terminée",
      "Retour au vert, terminée",
      "Révélation, phase en cours",
    ]);
  });

  it("stays on Detection while Blue observes and moves to Repair when it acts", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"), phase(3, "in_progress"));

    receive(toolCall(4, "call-4"), toolResult(5, "call-4"));
    receive(blueCall(6, "promql"), toolCall(7, "call-7", "blue", true));
    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Détection, 3 sur 6.",
    );

    receive(blueCall(8, "restart"));
    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Réparation, 4 sur 6.",
    );
    expect(segments().slice(2, 5)).toEqual([
      "Détection, terminée",
      "Réparation, phase en cours",
      "Retour au vert, pas encore atteinte",
    ]);
  });

  it("moves to Repair on Blue's first declaration too", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"), phase(3, "in_progress"));

    receive(blueCall(4, "declare"));

    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Réparation, 4 sur 6.",
    );
  });

  it("runs the clock from the events and on its own between them", async () => {
    await openLive();
    connect();

    // Received one second after the round opened.
    receive(opened(1));
    expect(roundClock()).toHaveTextContent("00:01écoulé");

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
    expect(card("Red · attaque").getByText("400")).toBeInTheDocument();
    expect(card("Blue · défense").getByText("558")).toBeInTheDocument();
    expect(
      card("Blue · défense").getByText("Blue, score du tournoi :"),
    ).toBeInTheDocument();

    receive(score(3, 60, 598));
    expect(card("Blue · défense").getByText("598")).toBeInTheDocument();
    expect(card("Blue · défense").queryByText("558")).not.toBeInTheDocument();
    expect(card("Red · attaque").getByText("400")).toBeInTheDocument();
  });

  it("keeps the round on screen and says so when the connection is lost", async () => {
    await openLive();
    connect();
    receive(opened(1), phase(2, "attack"));

    act(() => FakeEventSource.latest.drop());

    expect(status()).toHaveTextContent("Reconnexion…");
    expect(status()).toHaveTextContent("vous voyez le dernier état reçu");
    expect(status().querySelector(".ca-live")).not.toBeInTheDocument();
    expect(screen.getByText("Manche 07")).toBeInTheDocument();
    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Attaque, 2 sur 6.",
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
    expect(status()).toHaveTextContent(
      "Manche terminéeEn attente de la manche suivante.",
    );
    advance(120_000);
    expect(roundClock()).toHaveTextContent("07:41");
  });

  it.each<[string, LiveEvent[], string[]]>([
    [
      "the calm",
      [],
      [
        "Calme, terminée",
        "Attaque, sautée",
        "Détection, sautée",
        "Réparation, sautée",
        "Retour au vert, sautée",
        "Révélation, phase en cours",
      ],
    ],
    [
      "Red's turn",
      [phase(2, "attack")],
      [
        "Calme, terminée",
        "Attaque, terminée",
        "Détection, sautée",
        "Réparation, sautée",
        "Retour au vert, sautée",
        "Révélation, phase en cours",
      ],
    ],
    [
      "Blue's investigation",
      [phase(2, "attack"), phase(3, "in_progress"), blueCall(4, "logs")],
      [
        "Calme, terminée",
        "Attaque, terminée",
        "Détection, terminée",
        "Réparation, sautée",
        "Retour au vert, sautée",
        "Révélation, phase en cours",
      ],
    ],
    [
      "Blue's repair",
      [phase(2, "attack"), phase(3, "in_progress"), blueCall(4, "rollback")],
      [
        "Calme, terminée",
        "Attaque, terminée",
        "Détection, terminée",
        "Réparation, terminée",
        "Retour au vert, sautée",
        "Révélation, phase en cours",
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
        "Calme, terminée",
        "Attaque, terminée",
        "Détection, terminée",
        "Réparation, terminée",
        "Retour au vert, terminée",
        "Révélation, phase en cours",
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
        "Phase en cours : Révélation, 6 sur 6.",
      );
      const skipped = within(timeline())
        .getAllByRole("listitem")
        .filter((item) => item.textContent.endsWith("sautée"));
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

    expect(screen.getByText("Manche 08")).toBeInTheDocument();
    expect(status()).toHaveTextContent(/^En direct$/);
    expect(timeline()).toHaveAccessibleDescription(
      "Phase en cours : Calme, 1 sur 6.",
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
      "Manche 1 : gagnée par Blue",
      "Manche 2 : gagnée par Red",
      "Manche 3 : sans vainqueur",
      "Manche 4 : en cours",
    ]);
    const items = within(strip()).getAllByRole("listitem");
    expect(items[0]).toHaveClass(stripStyles.blue);
    expect(items[1]).toHaveClass(stripStyles.red);
    expect(items[0]).toHaveAttribute("title", "Manche 1 : gagnée par Blue");
    // The round in flight pulses; the others do not.
    expect(items[3]).toHaveClass(stripStyles.playing, "ca-live");
    expect(items[3]).toHaveAttribute("aria-current", "step");
    expect(items[0]).not.toHaveClass("ca-live");
    expect(
      within(strip()).getByRole("heading", { name: "Manches · Blue 1, Red 1" }),
    ).toBeInTheDocument();
  });

  it("colors the current round and stops its pulse when it finishes", async () => {
    await openLive();
    connect();
    receive(opened(1, ROUND_7, 1));

    receive(finished(2, ROUND_7, 1));

    const [cell] = within(strip()).getAllByRole("listitem");
    expect(cell).toHaveTextContent("Manche 1 : gagnée par Red");
    expect(cell).toHaveClass(stripStyles.red);
    expect(cell).not.toHaveClass("ca-live");
    expect(
      within(strip()).getByRole("heading", { name: "Manches · Blue 0, Red 1" }),
    ).toBeInTheDocument();
  });

  it("outlines the rounds it has no result for, and gives no count then", async () => {
    await openLive();
    connect();

    // The stream starts at round 7: the six before it were never received.
    receive(opened(1));

    expect(cells()).toEqual([
      "Manche 1 : résultat non chargé",
      "Manche 2 : résultat non chargé",
      "Manche 3 : résultat non chargé",
      "Manche 4 : résultat non chargé",
      "Manche 5 : résultat non chargé",
      "Manche 6 : résultat non chargé",
      "Manche 7 : en cours",
    ]);
    expect(within(strip()).getAllByRole("listitem")[0]).toHaveClass(
      stripStyles.unknown,
    );
    expect(
      within(strip()).getByRole("heading", { name: "Manches" }),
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
    "Latence réseau",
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
      .getByRole("region", { name: "Carte du trafic des services" })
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
    expect(sheet.getByText("Le corrigé de Red")).toBeInTheDocument();
    expect(sheet.getByText("masqué")).toHaveClass(stripStyles.masked);
    expectAttackHidden();
  });

  it("offers no way to reveal it before the end", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), phase(3, "in_progress"));

    const reveal = within(strip()).getByRole("button", { name: "Dévoiler" });
    expect(reveal).toBeDisabled();
    expect(
      within(strip()).getByText("Dévoilé à la fin de la manche."),
    ).toBeInTheDocument();

    act(() => reveal.click());

    expect(within(strip()).getByText("masqué")).toBeInTheDocument();
    expectAttackHidden();
  });

  it("reveals the fault and its target when the round is finished", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), phase(3, "in_progress"));
    const chip = within(strip()).getByText("masqué");

    receive(finished(30));

    // The same element, so that the blur lifts instead of being replaced.
    expect(chip).toHaveTextContent("Latence réseau · notifier");
    expect(chip).not.toHaveClass(stripStyles.masked);
    expect(
      within(strip()).queryByRole("button", { name: "Dévoiler" }),
    ).not.toBeInTheDocument();
  });

  it("says so when a round ended without an attack", async () => {
    await openLive();
    connect();

    receive(opened(1), finished(2));

    const chip = within(strip()).getByText("aucune attaque enregistrée");
    expect(chip).not.toHaveClass(stripStyles.masked);
    expect(
      within(strip()).queryByRole("button", { name: "Dévoiler" }),
    ).not.toBeInTheDocument();
  });

  it("hides the sheet again for the next round", async () => {
    await openLive();
    connect();
    receive(opened(1), attack(2), finished(3));
    expect(
      within(strip()).getByText("Latence réseau · notifier"),
    ).toBeInTheDocument();

    receive(opened(4, ROUND_8, 8), attack(5, { roundId: ROUND_8 }));

    expect(within(strip()).getByText("masqué")).toHaveClass(stripStyles.masked);
    expect(
      within(strip()).getByRole("button", { name: "Dévoiler" }),
    ).toBeDisabled();
    expectAttackHidden();
  });
});

describe("LivePage, the blocks", () => {
  it("places one titled card per block, the fight first", async () => {
    await openLive();

    const regions = screen
      .getAllByRole("region")
      .map((region) => region.getAttribute("aria-labelledby"))
      .map((id) => document.getElementById(id ?? "")?.textContent);

    expect(regions).toEqual([...BLOCKS, "Manches"]);
    for (const block of BLOCKS) {
      expect(
        card(block).getByRole("heading", { level: 2, name: block }),
      ).toBeInTheDocument();
    }
  });

  it("pairs them in rows: fight and usage, agents, chart and map", async () => {
    await openLive();

    const rowOf = (name: string) =>
      screen.getByRole("region", { name }).parentElement;

    expect(rowOf("Red · attaque")).toBe(rowOf("Blue · défense"));
    expect(rowOf("Latence p95 · gateway")).toBe(
      rowOf("Carte du trafic des services"),
    );
    expect(rowOf(ARENA)).toBe(rowOf("Consommation Claude"));
    expect(rowOf("Red · attaque")).not.toBe(
      rowOf("Carte du trafic des services"),
    );
    expect(rowOf("Carte du trafic des services")).not.toBe(rowOf(ARENA));
    // A block is the direct child of its row: the row sizes the card.
    for (const block of BLOCKS) {
      expect(rowOf(block)?.children).toHaveLength(2);
    }
  });

  it("puts the fight right under the header, the agent cards under it", async () => {
    await openLive();

    const fight = screen.getByRole("region", { name: ARENA })
      .parentElement as HTMLElement;
    const agents = screen.getByRole("region", { name: "Red · attaque" })
      .parentElement as HTMLElement;

    // Between the header and the fight: the switch of the view.
    expect(fight.previousElementSibling).toContainElement(
      screen.getByRole("group", { name: "Affichage" }),
    );
    expect(
      fight.previousElementSibling?.previousElementSibling,
    ).toContainElement(
      screen.getByRole("heading", { level: 1, name: "En direct" }),
    );
    expect(agents.previousElementSibling).toBe(fight);
  });
});

describe("LivePage, the simple view", () => {
  it("opens by default on the fight and the round in plain words, without the technical cards", async () => {
    renderApp("/live");
    await screen.findByRole("heading", { level: 1, name: "En direct" });

    expect(
      screen.getByRole("region", { name: "Ce qui se passe" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("region", { name: ARENA })).toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "Red · attaque" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Simple", pressed: true }),
    ).toBeInTheDocument();
  });
});

describe("LivePage, the sample round", () => {
  it("is off by default", async () => {
    await openLive();

    expect(page().queryByText("Données d'exemple")).not.toBeInTheDocument();
    expect(liveStore.getState().roundOrder).toEqual([]);
  });

  it("plays under a Sample data badge with ?demo=1", async () => {
    renderApp("/live?demo=1&vue=technique");
    await screen.findByRole("heading", { level: 1, name: "En direct" });
    await act(async () => {});

    expect(await screen.findByText("Manche 07")).toBeInTheDocument();
    expect(status()).toHaveTextContent("En direct");
    expect(status()).toHaveTextContent("Données d'exemple");
    expect(status()).toHaveTextContent(
      "Une manche d'exemple jouée dans ce navigateur, pas par l'arbitre.",
    );
    expect(cells().slice(-4)).toEqual([
      "Manche 4 : gagnée par Blue",
      "Manche 5 : gagnée par Red",
      "Manche 6 : gagnée par Blue",
      "Manche 7 : en cours",
    ]);
  });

  it("ignores any other value of the parameter", async () => {
    await openLive("/live?demo=0&vue=technique");

    expect(page().queryByText("Données d'exemple")).not.toBeInTheDocument();
    expect(liveStore.getState().roundOrder).toEqual([]);
  });
});
