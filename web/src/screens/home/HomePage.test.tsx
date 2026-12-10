import { act, cleanup, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  fakeIntersectionObserver,
  fakeReducedMotion,
  hidePage,
  showPage,
} from "../../motion/testing.ts";
import { renderApp } from "../../test/renderApp.tsx";

const TITLE = "Un modèle casse tout. Un autre répare.";

/** Opens Home inside the real shell and waits for the screen to load. */
async function openHome() {
  const router = renderApp("/");
  await screen.findByRole("heading", { level: 1 });
  return router;
}

/**
 * Fakes what the animations run on (intervals and animation frames) and
 * leaves `setTimeout` alone: Testing Library waits on it in `findBy*`.
 */
function fakeAnimationClock() {
  vi.useFakeTimers({
    toFake: [
      "setInterval",
      "clearInterval",
      "requestAnimationFrame",
      "cancelAnimationFrame",
      "performance",
      "Date",
    ],
  });
}

/**
 * Lets `ms` of animation time pass, 50 ms at a time, so React renders
 * between two ticks as it does in a browser.
 */
function advance(ms: number) {
  for (let elapsed = 0; elapsed < ms; elapsed += 50) {
    act(() => vi.advanceTimersByTime(Math.min(50, ms - elapsed)));
  }
}

const title = () => screen.getByRole("heading", { level: 1 });
/** What is on screen in an animated text: without its stable label. */
const onScreen = (element: Element) =>
  element.querySelector('[aria-hidden="true"]')?.textContent;
const typedVerb = () => onScreen(title());

const banner = () => screen.getByRole("link", { name: /Manche 07/ });
const preview = () =>
  screen.getByRole("region", { name: "Aperçu d'un match en direct" });
const stats = () =>
  within(
    screen.getByRole("region", { name: "Chaos Arena en chiffres" }),
  ).getAllByRole("listitem");
const statNumbers = () =>
  stats().map((stat) => onScreen(stat.firstElementChild as Element));
const steps = () =>
  screen.getByRole("region", {
    name: "Dix minutes. Six phases. Un vainqueur.",
  });
const security = () =>
  screen.getByRole("region", { name: "Aucune IA ne touche au cluster." });
const activeItems = (region: HTMLElement) =>
  within(region)
    .getAllByRole("listitem")
    .filter((item) => item.dataset.active === "true")
    .map((item) => within(item).queryByRole("heading")?.textContent ?? "row");
const stepBar = () =>
  steps().querySelector<HTMLElement>('[aria-hidden="true"] > div')?.style.width;
const terminalLines = () =>
  Array.from(
    preview().querySelectorAll('div[class*="terminal"] > div'),
    (line) => line.textContent?.replace(/\s+/g, " "),
  );

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  showPage();
});

describe("Home page: structure and copy", () => {
  it("has real headings, in order", async () => {
    await openHome();

    const outline = screen
      .getAllByRole("heading")
      .map((heading) => `${heading.tagName} ${heading.textContent}`);

    expect(title()).toHaveAccessibleName(TITLE);
    expect(outline.slice(1)).toEqual([
      "H2 Un match en 3 étapes",
      "H3 Tu choisis deux IA",
      "H3 Rouge casse, Bleu répare",
      "H3 On compte les points",
      "H2 Dix minutes. Six phases. Un vainqueur.",
      "H3 Calme",
      "H3 Attaque",
      "H3 Détection",
      "H3 Réparation",
      "H3 Retour au vert",
      "H3 Révélation",
      "H2 Aucune IA ne touche au cluster.",
      "H2 Les pannes de Rouge, et comment les contrer",
      "H3 Pod tué",
      "H3 Latence réseau",
      "H3 Perte de paquets",
      "H3 Réponses en erreur",
      "H3 CPU saturé",
      "H3 Mémoire saturée",
      "H3 Mauvaise configuration",
      "H3 Service arrêté",
      "H2 Les mots à connaître",
      "H2 Construit avec",
      "H2 Votre agent tient-il face au chaos ?",
    ]);
  });

  it("sits in the main landmark, under the top navigation", async () => {
    await openHome();

    expect(screen.getByRole("main")).toContainElement(title());
    expect(
      screen.getByRole("banner").querySelector('a[href="/new-match"]'),
    ).toHaveTextContent("Lancer un match");
  });

  it("links to the other screens through the route table", async () => {
    await openHome();

    const links = within(screen.getByRole("main"))
      .getAllByRole("link")
      .map((link) => [link.textContent, link.getAttribute("href")]);

    expect(links).toEqual([
      ["En direct Manche 07 · Blue 538 – Red 412", "/live"],
      ["Lancer un match", "/new-match"],
      ["Voir le match en direct", "/live"],
      ["Voir qui gagne", "/results"],
      ["Revoir une manche", "/replay"],
      ["Lancer un match", "/new-match"],
    ]);
  });

  it.each([
    { link: /Manche 07/, path: "/live", screenTitle: "En direct" },
    {
      link: "Voir le match en direct",
      path: "/live",
      screenTitle: "En direct",
    },
    { link: "Revoir une manche", path: "/replay", screenTitle: "Replay" },
    { link: "Voir qui gagne", path: "/results", screenTitle: "Résultats" },
  ])("goes to $path through $link", async ({ link, path, screenTitle }) => {
    const router = await openHome();

    await userEvent.click(screen.getByRole("link", { name: link }));

    expect(
      await screen.findByRole("heading", { level: 1, name: screenTitle }),
    ).toBeInTheDocument();
    expect(router.state.location.pathname).toBe(path);
  });

  it("goes to New match through both calls to action", async () => {
    for (const index of [0, 1]) {
      const router = await openHome();
      const actions = within(screen.getByRole("main")).getAllByRole("link", {
        name: "Lancer un match",
      });
      expect(actions).toHaveLength(2);

      await userEvent.click(actions[index]);

      expect(
        await screen.findByRole("heading", { level: 1, name: "Nouveau match" }),
      ).toBeInTheDocument();
      expect(router.state.location.pathname).toBe("/new-match");
      cleanup();
    }
  });

  it("shows the hero: logo, live score banner, subtitle", async () => {
    await openHome();

    const logo = screen.getByRole("img", { name: "Logo Chaos Arena" });
    expect(logo).toHaveAttribute("width", "96");
    expect(banner()).toHaveAccessibleName(
      "En direct Manche 07 · Blue 538 – Red 412",
    );
    expect(
      screen.getByText(
        "Chaos Arena fait s'affronter deux intelligences artificielles sur une petite appli web de démo. L'IA Rouge essaie de la casser, l'IA Bleue doit trouver la panne et la réparer. Le but : savoir quelle IA est la meilleure pour attaquer, et laquelle est la meilleure pour défendre.",
      ),
    ).toBeInTheDocument();
  });

  it("shows the live preview: window title, both sides, terminal, chart", async () => {
    await openHome();
    const card = within(preview());

    expect(card.getByText(/arena · manche 07/)).toBeInTheDocument();
    expect(card.getByText("00:00")).toBeInTheDocument();
    expect(card.getByText("Sonnet 5.5").parentElement).toHaveTextContent(
      "Red Sonnet 5.5",
    );
    expect(card.getByText("Opus 5.5").parentElement).toHaveTextContent(
      "Blue Opus 5.5",
    );
    expect(card.getByText("412")).toBeInTheDocument();
    expect(card.getByText("538")).toBeInTheDocument();
    expect(card.getByText("latence p95 · gateway")).toBeInTheDocument();
    expect(card.getByText("120 ms")).toBeInTheDocument();
    expect(
      card.getByRole("img", {
        name: "La latence monte pendant l'attaque, puis redescend",
      }),
    ).toBeInTheDocument();
    // The whole line for assistive technology, whatever is typed so far.
    expect(
      card.getByText("surveille le p95 et les erreurs…"),
    ).toBeInTheDocument();
  });

  it("shows the four stats, the last one static", async () => {
    await openHome();

    expect(stats().map((stat) => stat.lastElementChild?.textContent)).toEqual([
      "types de pannes au catalogue",
      "manches par tournoi",
      "modèles au choix, dont 4 Claude",
      "accès direct au cluster pour une IA",
    ]);
    // What assistive technology reads: the final values, from the start.
    expect(
      stats().map(
        (stat) => stat.querySelector("span > span:first-child")?.textContent,
      ),
    ).toEqual(["8", "20", "5", "0"]);
  });

  it("shows the six steps of a round, numbered", async () => {
    await openHome();
    const block = within(steps());

    expect(block.getByText("Déroulé d'une manche")).toBeInTheDocument();
    expect(
      block.getAllByRole("listitem").map((step) => step.textContent),
    ).toEqual([
      "01CalmeTrafic k6 régulier, tous les SLO au vert.",
      "02AttaqueRed choisit une panne et la justifie.",
      "03DétectionBlue doit remarquer seul que quelque chose cloche.",
      "04RéparationInvestigation, action minimale, diagnostic.",
      "05Retour au vertDiagnostic correct et SLO au vert, ou 10 minutes.",
      "06RévélationLe corrigé secret de Red est dévoilé.",
    ]);
  });

  it("shows the security statement and the referee verdicts", async () => {
    await openHome();
    const block = within(security());

    expect(block.getByText("Sécurité")).toBeInTheDocument();
    expect(
      block.getByText(
        "Red et Blue ne peuvent que demander. L'arbitre vérifie l'outil, les limites et le budget, puis exécute ou refuse. Tout est journalisé.",
      ),
    ).toBeInTheDocument();
    const verdicts = block.getByRole("list", {
      name: "Exemples de verdicts de l'arbitre",
    });
    expect(
      within(verdicts)
        .getAllByRole("listitem")
        .map((row) => Array.from(row.children, (cell) => cell.textContent)),
    ).toEqual([
      ["autorisé", "promql(p95 by service)", "lecture seule"],
      ["autorisé", "restart(deployment=tasks)", "1 action sur 4"],
      ["refusé", 'exec(pod=tasks, cmd="rm -rf /")', "outil interdit"],
      ["refusé", "scale(notifier, replicas=40)", "hors limites (1 à 5)"],
    ]);
  });

  it("lists what the project is built with, once for assistive technology", async () => {
    await openHome();
    const block = screen.getByRole("region", { name: "Construit avec" });

    const [list, ...others] = within(block).getAllByRole("list");
    expect(others).toEqual([]);
    expect(
      within(list)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual([
      "Claude",
      "Rust",
      "axum",
      "kube-rs",
      "Chaos Mesh",
      "Prometheus",
      "Argo CD",
      "GitHub Actions",
      "k3d",
      "k6",
    ]);
    // The copy that makes the scroll seamless is hidden.
    const copy = block.querySelector('ul[aria-hidden="true"]');
    expect(copy?.children).toHaveLength(10);
    expect(block.querySelector(".motion-marquee")).toContainElement(list);
  });

  it("closes on the call to action and the footer", async () => {
    await openHome();
    const band = within(
      screen.getByRole("region", {
        name: "Votre agent tient-il face au chaos ?",
      }),
    );

    expect(
      band.getByText(
        "Choisissez les modèles Claude et les règles, et laissez l'arène trancher.",
      ),
    ).toBeInTheDocument();
    expect(band.getByRole("link", { name: "Lancer un match" })).toHaveAttribute(
      "href",
      "/new-match",
    );
    expect(
      screen.getByText("Chaos Arena · un projet d'apprentissage DevOps et IA"),
    ).toBeInTheDocument();
    expect(screen.getByText("v1")).toBeInTheDocument();
  });

  it("marks the sample match as sample data, and nothing else", async () => {
    await openHome();

    const badges = screen.getAllByText("Données d'exemple");
    expect(badges).toHaveLength(3);
    // Next to the live score banner, over the demonstration fight, and in
    // the title of the preview window.
    expect(badges[0].parentElement).toContainElement(banner());
    expect(
      screen.getByRole("region", { name: "Combat de démonstration" }),
    ).toContainElement(badges[1]);
    expect(preview()).toContainElement(badges[2]);
    expect(badges[2].parentElement).toHaveTextContent("arena · manche 07");
  });

  it("hides decorative graphics and announces nothing on its own", async () => {
    await openHome();
    const main = screen.getByRole("main");

    for (const decoration of main.querySelectorAll(".ca-live, .ca-caret")) {
      expect(decoration.closest('[aria-hidden="true"]')).not.toBeNull();
    }
    expect(main.querySelectorAll(".ca-live")).toHaveLength(2);
    expect(main.querySelector("[aria-live], [role=status], [role=alert]")).toBe(
      null,
    );
  });

  it("reveals its sections on scroll and animates its entrance", async () => {
    await openHome();
    const main = screen.getByRole("main");

    expect(main.querySelectorAll("section.ca-reveal")).toHaveLength(5);
    expect(main.querySelectorAll(".ca-up")).toHaveLength(6);
  });
});

describe("Home page: motion", () => {
  it("types the verb of the title and moves on to the next every 3 s", async () => {
    fakeAnimationClock();
    await openHome();
    expect(typedVerb()).toBe("|");

    advance(100);
    expect(typedVerb()).toBe("ré|");
    advance(300);
    expect(typedVerb()).toBe("répare.|");
    advance(2500);
    expect(typedVerb()).toBe("répare.|");

    advance(100);
    expect(typedVerb()).toBe("|");
    advance(700);
    expect(typedVerb()).toBe("diagnostique.|");

    advance(2300 + 3000);
    expect(typedVerb()).toBe("|");
    advance(500);
    expect(typedVerb()).toBe("tient bon.|");

    advance(2500 + 400);
    expect(typedVerb()).toBe("répare.|");
    // Screen readers keep the same title all along.
    expect(title()).toHaveAccessibleName(TITLE);
  });

  it("counts the stats up from zero in one second", async () => {
    fakeAnimationClock();
    await openHome();
    expect(statNumbers()).toEqual(["0", "0", "0", "0"]);

    advance(500);
    const halfway = statNumbers().map(Number);
    expect(halfway[0]).toBe(7);
    expect(halfway[1]).toBeGreaterThanOrEqual(17);
    expect(halfway[1]).toBeLessThan(20);

    advance(600);
    expect(statNumbers()).toEqual(["8", "20", "5", "0"]);
  });

  it("plays the sample round: same scores in the banner and the preview", async () => {
    fakeAnimationClock();
    await openHome();

    advance(8000);
    expect(banner()).toHaveAccessibleName(
      "En direct Manche 07 · Blue 558 – Red 412",
    );
    expect(within(preview()).getByText("558")).toBeInTheDocument();
    expect(within(preview()).getByText("00:08")).toBeInTheDocument();
    expect(within(preview()).getByText("248 ms")).toBeInTheDocument();

    advance(300);
    expect(terminalLines()).toEqual([
      "blue promql p95 by service → tasks 640 mspromql",
    ]);

    advance(37_700);
    expect(banner()).toHaveAccessibleName(
      "En direct Manche 07 · Blue 628 – Red 419",
    );
    expect(within(preview()).getByText("628")).toBeInTheDocument();
    expect(within(preview()).getByText("419")).toBeInTheDocument();
    expect(terminalLines()).toHaveLength(4);
  });

  it("extends the latency line every second and moves its head", async () => {
    fakeAnimationClock();
    await openHome();
    const chart = within(preview()).getByRole("img");
    const line = () => chart.querySelectorAll("path")[1].getAttribute("d");
    const head = () => chart.querySelector("g")?.style.transform;

    expect(line()).toBe("M0 150.3");
    expect(head()).toBe("translate(0px, 150.3px)");

    advance(2000);
    expect(line()).toBe("M0 150.3 L10 149.4 L20 148.6");
    expect(head()).toBe("translate(20px, 148.6px)");

    // The round loops: the line starts over after one minute.
    advance(58_000);
    expect(line()).toBe("M0 150.3");
  });

  it("walks through the round steps every 1.5 s, filling the bar", async () => {
    fakeAnimationClock();
    await openHome();
    expect(activeItems(steps())).toEqual(["Calme"]);
    expect(stepBar()).toBe("16.7%");

    advance(1500);
    expect(activeItems(steps())).toEqual(["Attaque"]);
    expect(stepBar()).toBe("33.3%");

    advance(1500 * 4);
    expect(activeItems(steps())).toEqual(["Révélation"]);
    expect(stepBar()).toBe("100%");

    advance(1500);
    expect(activeItems(steps())).toEqual(["Calme"]);
  });

  it("highlights the referee verdicts one after another, every 2 s", async () => {
    fakeAnimationClock();
    await openHome();
    const highlighted = () =>
      within(security())
        .getAllByRole("listitem")
        .map((row) => row.dataset.active === "true");

    expect(highlighted()).toEqual([true, false, false, false]);
    advance(2000);
    expect(highlighted()).toEqual([false, true, false, false]);
    advance(6000);
    expect(highlighted()).toEqual([true, false, false, false]);
  });
});

describe("Home page: off-screen and hidden tab", () => {
  it("animates nothing until a block scrolls into view", async () => {
    fakeAnimationClock();
    const viewport = fakeIntersectionObserver();
    await openHome();
    const blocks = screen
      .getByRole("main")
      .querySelectorAll<HTMLElement>("[data-motion]");

    expect(blocks).toHaveLength(7);
    for (const block of blocks) {
      expect(block).toHaveAttribute("data-motion", "paused");
    }
    expect(viewport.observerCount).toBe(7);
    expect(vi.getTimerCount()).toBe(0);
    advance(10_000);
    expect(typedVerb()).toBe("|");
    expect(statNumbers()).toEqual(["0", "0", "0", "0"]);
    expect(activeItems(steps())).toEqual(["Calme"]);
    expect(within(preview()).getByText("00:00")).toBeInTheDocument();
  });

  it("runs each block only while it is on screen", async () => {
    fakeAnimationClock();
    const viewport = fakeIntersectionObserver();
    await openHome();
    const hero = title().closest("section") as HTMLElement;

    viewport.show(hero);
    expect(hero).toHaveAttribute("data-motion", "running");
    advance(400);
    expect(typedVerb()).toBe("répare.|");
    // The other blocks did not move.
    expect(activeItems(steps())).toEqual(["Calme"]);
    expect(statNumbers()).toEqual(["0", "0", "0", "0"]);

    viewport.hide(hero);
    expect(hero).toHaveAttribute("data-motion", "paused");
    expect(vi.getTimerCount()).toBe(0);

    viewport.show(steps());
    advance(1500);
    expect(activeItems(steps())).toEqual(["Attaque"]);
    expect(typedVerb()).toBe("répare.|");
  });

  it("keeps the banner and the preview on the same round when one is off-screen", async () => {
    fakeAnimationClock();
    const viewport = fakeIntersectionObserver();
    await openHome();
    const hero = title().closest("section") as HTMLElement;

    // Only the hero is on screen: the round advances, the preview sleeps.
    viewport.show(hero);
    advance(8000);
    expect(banner()).toHaveAccessibleName(
      "En direct Manche 07 · Blue 558 – Red 412",
    );
    expect(within(preview()).getByText("00:00")).toBeInTheDocument();

    // The preview scrolls into view: it joins the round where it is.
    viewport.show(preview());
    expect(within(preview()).getByText("00:08")).toBeInTheDocument();
    expect(within(preview()).getByText("558")).toBeInTheDocument();

    // Neither is on screen: the round stops.
    viewport.hide(hero);
    viewport.hide(preview());
    expect(vi.getTimerCount()).toBe(0);
    advance(5000);
    expect(within(preview()).getByText("00:08")).toBeInTheDocument();
  });

  it("starts the count-up once 40 % of the stats row is on screen", async () => {
    fakeAnimationClock();
    const viewport = fakeIntersectionObserver();
    await openHome();

    expect(viewport.thresholds.filter((share) => share === 0.4)).toHaveLength(
      1,
    );
  });

  it("stops every timer while the tab is hidden, and resumes after", async () => {
    fakeAnimationClock();
    await openHome();
    advance(1500);
    expect(activeItems(steps())).toEqual(["Attaque"]);

    hidePage();
    expect(vi.getTimerCount()).toBe(0);
    advance(60_000);
    expect(activeItems(steps())).toEqual(["Attaque"]);
    expect(within(preview()).getByText("00:01")).toBeInTheDocument();

    showPage();
    advance(1500);
    expect(activeItems(steps())).toEqual(["Détection"]);
  });

  it("leaves no timer and no observer behind when the user leaves the page", async () => {
    fakeAnimationClock();
    const viewport = fakeIntersectionObserver();
    await openHome();
    viewport.show();
    advance(250);
    expect(vi.getTimerCount()).toBeGreaterThan(0);
    expect(viewport.observerCount).toBe(7);

    cleanup();

    expect(vi.getTimerCount()).toBe(0);
    expect(viewport.observerCount).toBe(0);
  });
});

describe("Home page: reduced motion", () => {
  it("shows the final state of every animation, with no timer running", async () => {
    fakeAnimationClock();
    const system = fakeReducedMotion(true);
    await openHome();

    const finalState = () => ({
      verb: typedVerb(),
      banner: banner().textContent,
      clock: within(preview()).getByText(/^00:\d\d$/).textContent,
      terminal: terminalLines(),
      latency: within(preview()).getByText(/\d+ ms$/).textContent,
      chartPoints: within(preview())
        .getByRole("img")
        .querySelectorAll("path")[1]
        .getAttribute("d")
        ?.split(" L").length,
      stats: statNumbers(),
      step: activeItems(steps()),
      stepBar: stepBar(),
      verdict: activeItems(security()),
    });
    const expected = {
      verb: "répare.|",
      banner: "En direct Manche 07 · Blue 628 – Red 419",
      clock: "00:59",
      terminal: [
        "blue pods(arena) → 5/5 Running",
        "blue logs tasks | grep notifier → timeouts",
        "blue declare(tasks, network_latency) → correct",
        "blue SLO au vert · manche gagnéeSLO au vert · manche gagnée",
      ],
      latency: "128 ms",
      chartPoints: 60,
      stats: ["8", "20", "5", "0"],
      step: ["Révélation"],
      stepBar: "100%",
      verdict: [],
    };

    expect(finalState()).toEqual(expected);
    expect(vi.getTimerCount()).toBe(0);

    advance(120_000);
    expect(finalState()).toEqual(expected);
    expect(system.listenerCount).toBeGreaterThan(0);
  });

  it("keeps the same content as with motion", async () => {
    fakeReducedMotion(true);
    await openHome();

    expect(title()).toHaveAccessibleName(TITLE);
    expect(screen.getAllByRole("heading")).toHaveLength(25);
    expect(within(screen.getByRole("main")).getAllByRole("link")).toHaveLength(
      6,
    );
    expect(screen.getAllByText("Données d'exemple")).toHaveLength(3);
    expect(stats()).toHaveLength(4);
    expect(within(steps()).getAllByRole("listitem")).toHaveLength(6);
    expect(within(security()).getAllByRole("listitem")).toHaveLength(4);
  });

  it("stops and starts with the system setting", async () => {
    fakeAnimationClock();
    const system = fakeReducedMotion(false);
    await openHome();
    advance(1500);
    expect(activeItems(steps())).toEqual(["Attaque"]);

    system.change(true);
    expect(vi.getTimerCount()).toBe(0);
    expect(activeItems(steps())).toEqual(["Révélation"]);
    expect(typedVerb()).toBe("répare.|");

    system.change(false);
    advance(1500);
    expect(activeItems(steps())).toEqual(["Détection"]);

    cleanup();
    expect(system.listenerCount).toBe(0);
  });
});
