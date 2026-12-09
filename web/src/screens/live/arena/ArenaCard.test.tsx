/**
 * The arena card with WebGL mocked: the 3D stage (`stage.ts`) is replaced by
 * a recorder, so these tests check what the card gives the scene, when, and
 * what it releases. The scene itself is tested in stage.test.ts.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react";
import { userEvent } from "@testing-library/user-event";
import { createMemoryRouter } from "react-router";
import { RouterProvider } from "react-router/dom";
import {
  afterEach,
  beforeEach,
  describe,
  expect,
  it,
  vi,
  type Mock,
} from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import {
  attack,
  event,
  finished,
  opened,
  pricedUsage,
  score,
  text,
  toolCall,
} from "../../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../../live/index.ts";
import { initialLiveState } from "../../../live/store.ts";
import {
  fakeIntersectionObserver,
  fakeReducedMotion,
  hidePage,
  showPage,
} from "../../../motion/testing.ts";
import { setTheme } from "../../../theme/theme.ts";
import type { Phase } from "../../../types/index.ts";
import { ArenaCard } from "./ArenaCard.tsx";
import { ARENA_STORAGE_KEY } from "./preference.ts";
import type { StageOptions } from "./stage.ts";
import type { ArenaView } from "./view.ts";

type FakeStage = {
  canvas: HTMLCanvasElement;
  options: StageOptions;
  update: Mock<(view: ArenaView) => void>;
  setPalette: Mock;
  setReducedMotion: Mock<(reduced: boolean) => void>;
  setRunning: Mock<(running: boolean) => void>;
  resize: Mock;
  dispose: Mock;
  disposed: boolean;
};

const mocks = vi.hoisted(() => ({
  webgl: true,
  failOnCreate: false,
  stages: [] as FakeStage[],
}));

vi.mock("./webgl.ts", () => ({
  supportsWebGL: () => mocks.webgl,
  resetWebGLProbe: () => {},
}));

vi.mock("./stage.ts", () => ({
  createArenaStage: (canvas: HTMLCanvasElement, options: StageOptions) => {
    if (mocks.failOnCreate) {
      throw new Error("WebGL not supported");
    }
    const stage: FakeStage = {
      canvas,
      options,
      update: vi.fn(),
      setPalette: vi.fn(),
      setReducedMotion: vi.fn(),
      setRunning: vi.fn(),
      resize: vi.fn(),
      dispose: vi.fn(() => {
        stage.disposed = true;
      }),
      disposed: false,
    };
    mocks.stages.push(stage);
    return stage;
  },
}));

/** A `ResizeObserver` the test drives: jsdom has none. */
class FakeResizeObserver {
  static instances: FakeResizeObserver[] = [];
  readonly observed = new Set<Element>();
  disconnected = false;
  readonly callback: ResizeObserverCallback;
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
    FakeResizeObserver.instances.push(this);
  }
  observe(element: Element) {
    this.observed.add(element);
  }
  unobserve(element: Element) {
    this.observed.delete(element);
  }
  disconnect() {
    this.disconnected = true;
    this.observed.clear();
  }
  resize() {
    this.callback([], this as unknown as ResizeObserver);
  }
}

/** The arena alone, at `/live`, with a second screen to leave it for. */
function renderArena() {
  const router = createMemoryRouter(
    [
      { path: "/live", element: <ArenaCard /> },
      { path: "/usage", element: <p>Usage</p> },
    ],
    { initialEntries: ["/live"] },
  );
  render(<RouterProvider router={router} />);
  return router;
}

function connect(): void {
  act(() => FakeEventSource.latest.open());
}

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

function phase(seq: number, name: Phase): LiveEvent {
  return event(seq, { type: "round.phase", data: { phase: name } });
}

const region = () => screen.getByRole("region", { name: /^Arène/ });
const scene = () => within(region()).queryByRole("img");
const toggle = () => within(region()).getByRole("button");
/** The stage created last. */
const stage = () => {
  const latest = mocks.stages.at(-1);
  if (latest === undefined) {
    throw new Error("no stage was created");
  }
  return latest;
};
/** The view the scene shows now. */
const shown = (): ArenaView =>
  stage().update.mock.lastCall?.[0] ?? stage().options.view;

async function sceneCreated(count = 1): Promise<void> {
  await waitFor(() => expect(mocks.stages).toHaveLength(count));
}

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
  mocks.webgl = true;
  mocks.failOnCreate = false;
  mocks.stages.length = 0;
  FakeResizeObserver.instances.length = 0;
  vi.stubGlobal("ResizeObserver", FakeResizeObserver);
});

afterEach(() => {
  showPage();
  setTheme("light");
  window.localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("ArenaCard, the scene", () => {
  it("draws the arena in a canvas that assistive technology skips", async () => {
    renderArena();
    await sceneCreated();

    const { canvas, options } = stage();
    expect(region()).toContainElement(canvas);
    expect(canvas.closest("[aria-hidden='true']")).not.toBeNull();
    expect(options.reducedMotion).toBe(false);
    expect(options.running).toBe(true);
    expect(options.palette.dark).toBe(false);
    expect(options.view.round).toBeNull();
  });

  it("describes what it shows: who leads, what each side does", async () => {
    renderArena();
    connect();
    receive(opened(1), score(2, 20, 558), text(3, "red", "Thinking."));
    await sceneCreated();

    expect(scene()).toHaveAccessibleName(
      "Blue mène 558 à 400 : la baie s'allume en bleu. Red tape au clavier. Blue se repose. Le service est sain.",
    );
  });

  it("follows the round: who types, the attack, the lead and the result", async () => {
    renderArena();
    connect();
    await sceneCreated();

    receive(opened(1), phase(2, "attack"));
    expect(shown().poses).toEqual({ red: "typing", blue: "idle" });
    expect(shown().health).toBe("healthy");

    receive(attack(3), phase(4, "in_progress"), toolCall(5, "call-5"));
    expect(shown().health).toBe("fault");
    expect(shown().poses.blue).toBe("typing");

    receive(score(6, 60, 598));
    expect(shown().leader).toBe("blue");
    expect(shown().mix).toBeGreaterThan(0);

    receive(finished(7));
    expect(shown().poses).toEqual({ red: "cheer", blue: "slump" });
    expect(shown().health).toBe("healthy");
  });

  it("never hands the scene or its description Red's text or attack", async () => {
    const SECRETS = [
      "SECRET-PLAN",
      "network_latency",
      "Latence réseau",
      "notifier",
      "Blue missed two network faults",
      "600",
    ];
    renderArena();
    connect();
    await sceneCreated();

    receive(
      opened(1),
      phase(2, "attack"),
      text(3, "red", "SECRET-PLAN: network_latency on notifier, 600 ms."),
      pricedUsage(4, "red", 1200),
      attack(5),
      phase(6, "in_progress"),
      score(7, 20, 558),
    );

    // Every view the scene was given; the palette comes from the tokens.
    const handed = () =>
      JSON.stringify([stage().options.view, ...stage().update.mock.calls]);
    for (const secret of SECRETS) {
      expect(handed()).not.toContain(secret);
      expect(region().innerHTML).not.toContain(secret);
    }
    // That Red wrote and attacked is no secret.
    expect(shown().health).toBe("fault");

    // Nor after the round: the arena never shows the attack.
    receive(finished(8));
    for (const secret of SECRETS) {
      expect(handed()).not.toContain(secret);
      expect(region().innerHTML).not.toContain(secret);
    }
  });

  it("renders nothing again for events that change nothing it shows", async () => {
    renderArena();
    connect();
    receive(opened(1), phase(2, "in_progress"), toolCall(3, "call-3"));
    await sceneCreated();
    const updates = stage().update.mock.calls.length;

    receive(
      event(4, {
        type: "slo.sample",
        data: {
          gateway_error_rate: 0.002,
          gateway_latency_p95_ms: 640,
          service_latency_p95_ms: { gateway: 640, tasks: 620, notifier: 31 },
        },
      }),
    );

    expect(stage().update.mock.calls.length).toBe(updates);
  });
});

describe("ArenaCard, drawing as little as possible", () => {
  it("draws only while the scene is on screen and the tab visible", async () => {
    const observer = fakeIntersectionObserver();
    renderArena();
    await sceneCreated();
    expect(stage().options.running).toBe(false);

    observer.show();
    expect(stage().setRunning).toHaveBeenLastCalledWith(true);

    hidePage();
    expect(stage().setRunning).toHaveBeenLastCalledWith(false);

    showPage();
    expect(stage().setRunning).toHaveBeenLastCalledWith(true);

    observer.hide();
    expect(stage().setRunning).toHaveBeenLastCalledWith(false);
  });

  it("tells the scene when the user asks for less motion", async () => {
    const motion = fakeReducedMotion(true);
    renderArena();
    await sceneCreated();
    expect(stage().options.reducedMotion).toBe(true);

    motion.change(false);

    expect(stage().setReducedMotion).toHaveBeenLastCalledWith(false);
  });

  it("repaints the scene in the colors of the other theme", async () => {
    renderArena();
    await sceneCreated();

    act(() => setTheme("dark"));

    const [palette] = stage().setPalette.mock.lastCall ?? [];
    expect(palette.dark).toBe(true);
  });

  it("redraws at the new pixel ratio when the window moves to another screen", async () => {
    const media = fakeReducedMotion(false);
    renderArena();
    await sceneCreated();

    // A change of another media query: the ratio is the same.
    media.change(false);
    expect(stage().resize).not.toHaveBeenCalled();

    vi.stubGlobal("devicePixelRatio", 2);
    media.change(false);
    expect(stage().resize).toHaveBeenCalledOnce();
  });

  it("resizes the scene with its box", async () => {
    renderArena();
    await sceneCreated();
    const [observer] = FakeResizeObserver.instances;

    act(() => observer.resize());

    expect(stage().resize).toHaveBeenCalledOnce();
  });
});

describe("ArenaCard, hiding the arena", () => {
  it("hides the scene, releases it and remembers the choice", async () => {
    const user = userEvent.setup();
    renderArena();
    await sceneCreated();
    expect(toggle()).toHaveAccessibleName("Masquer l'arène");
    expect(toggle()).toHaveAttribute("aria-expanded", "true");

    await user.click(toggle());

    expect(toggle()).toHaveAccessibleName("Afficher l'arène");
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    expect(scene()).not.toBeInTheDocument();
    expect(stage().dispose).toHaveBeenCalledOnce();
    expect(window.localStorage.getItem(ARENA_STORAGE_KEY)).toBe("hidden");

    await user.click(toggle());

    await sceneCreated(2);
    expect(window.localStorage.getItem(ARENA_STORAGE_KEY)).toBe("shown");
  });

  it("starts hidden in a browser where it was hidden, and loads no scene", async () => {
    window.localStorage.setItem(ARENA_STORAGE_KEY, "hidden");
    renderArena();

    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    await act(async () => {});
    expect(scene()).not.toBeInTheDocument();
    expect(mocks.stages).toHaveLength(0);
  });

  it("names what the button controls", async () => {
    renderArena();
    await sceneCreated();

    const controlled = document.getElementById(
      toggle().getAttribute("aria-controls") ?? "",
    );
    expect(controlled).toContainElement(scene());
  });
});

describe("ArenaCard, without 3D", () => {
  it("shows a still picture where WebGL is missing, with the same description", async () => {
    mocks.webgl = false;
    renderArena();
    connect();
    receive(opened(1), score(2, 20, 558));

    expect(
      within(region()).getByText(
        "Image fixe : la 3D n'est pas disponible dans ce navigateur.",
      ),
    ).toBeInTheDocument();
    expect(scene()).toHaveAccessibleName(/^Blue mène 558 à 400/);
    await act(async () => {});
    expect(mocks.stages).toHaveLength(0);
  });

  it("shows the still picture when the scene cannot be created", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    mocks.failOnCreate = true;
    renderArena();

    expect(
      await within(region()).findByText(
        "Image fixe : la 3D n'est pas disponible dans ce navigateur.",
      ),
    ).toBeInTheDocument();
    expect(scene()).toBeInTheDocument();
  });

  it("shows the still picture when drawing fails later, and releases the scene", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    renderArena();
    await sceneCreated();

    act(() => stage().options.onError(new Error("context lost")));

    expect(
      within(region()).getByText(
        "Image fixe : la 3D n'est pas disponible dans ce navigateur.",
      ),
    ).toBeInTheDocument();
    expect(stage().dispose).toHaveBeenCalledOnce();
  });
});

describe("ArenaCard, leaving and coming back", () => {
  it("leaves no scene, observer or subscription behind, visit after visit", async () => {
    const observer = fakeIntersectionObserver();
    const motion = fakeReducedMotion(false);
    const subscribe = liveStore.subscribe;
    let subscriptions = 0;
    vi.spyOn(liveStore, "subscribe").mockImplementation((listener) => {
      subscriptions += 1;
      const unsubscribe = subscribe(listener);
      return () => {
        subscriptions -= 1;
        unsubscribe();
      };
    });
    const router = renderArena();

    for (let visit = 1; visit <= 3; visit += 1) {
      await sceneCreated(visit);
      expect(mocks.stages.filter((created) => !created.disposed)).toHaveLength(
        1,
      );

      await act(() => router.navigate("/usage"));

      expect(mocks.stages.every((created) => created.disposed)).toBe(true);
      expect(
        FakeResizeObserver.instances.every((one) => one.disconnected),
      ).toBe(true);
      expect(observer.observerCount).toBe(0);
      expect(motion.listenerCount).toBe(0);
      expect(subscriptions).toBe(0);

      await act(() => router.navigate("/live"));
    }
  });
});
