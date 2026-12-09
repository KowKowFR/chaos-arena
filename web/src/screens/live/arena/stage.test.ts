/**
 * The stage with a real Babylon.js scene on a null engine: everything but
 * the drawing itself, which needs WebGL and is checked in a browser.
 */
import { NullEngine } from "@babylonjs/core/Engines/nullEngine";
import { EngineStore } from "@babylonjs/core/Engines/engineStore";
import type { StandardMaterial } from "@babylonjs/core/Materials/standardMaterial";
import { afterEach, describe, expect, it, vi } from "vitest";
import { readPalette, sceneColors, type ArenaPalette } from "./palette.ts";
import {
  createArenaStage,
  type ArenaStage,
  type StageOptions,
} from "./stage.ts";
import { arenaView, type ArenaInput, type ArenaView } from "./view.ts";

const LIGHT: ArenaPalette = readPalette(
  (token) =>
    ({
      "--bg": "#F7F7F8",
      "--sf": "#FFFFFF",
      "--sf2": "#F1F2F4",
      "--bd": "#E6E7EA",
      "--tx": "#0B0C0F",
      "--mu": "#5B616E",
      "--re": "#BA162A",
      "--bl": "#3456CF",
      "--gr": "#036F44",
      "--am": "#925001",
    })[token],
  false,
);
const DARK: ArenaPalette = readPalette(
  (token) =>
    ({
      "--bg": "#0B0C0F",
      "--sf": "#131418",
      "--sf2": "#1A1C21",
      "--bd": "#25272E",
      "--tx": "#EDEEF0",
      "--mu": "#9BA1AD",
      "--re": "#FF6369",
      "--bl": "#7C9CFF",
      "--gr": "#4CC38A",
      "--am": "#F0A04B",
    })[token],
  true,
);

function view(overrides: Partial<ArenaInput> = {}): ArenaView {
  return arenaView({
    live: true,
    round: "round-7",
    phase: "in_progress",
    winner: null,
    attacked: true,
    points: { red: 412, blue: 538 },
    active: { red: false, blue: true },
    started: { red: true, blue: true },
    ...overrides,
  });
}

type Opened = { stage: ArenaStage; engine: NullEngine; onError: () => void };

const opened: ArenaStage[] = [];

function open(options: Partial<StageOptions> = {}): Opened {
  let engine: NullEngine | undefined;
  const onError = vi.fn();
  const stage = createArenaStage(document.createElement("canvas"), {
    view: view(),
    palette: LIGHT,
    reducedMotion: false,
    running: true,
    onError,
    createEngine: () => {
      engine = new NullEngine();
      return engine;
    },
    ...options,
  });
  opened.push(stage);
  if (engine === undefined) {
    throw new Error("no engine");
  }
  return { stage, engine, onError };
}

afterEach(() => {
  opened.splice(0).forEach((stage) => stage.dispose());
});

const material = (engine: NullEngine, name: string) =>
  engine.scenes[0].materials.find(
    (candidate) => candidate.name === name,
  ) as StandardMaterial;

describe("createArenaStage", () => {
  it("builds the arena from primitives in one scene", () => {
    const { engine } = open();

    expect(engine.scenes).toHaveLength(1);
    const scene = engine.scenes[0];
    expect(scene.meshes.length).toBeGreaterThan(30);
    expect(scene.textures).toHaveLength(0);
    // Nothing reacts to the pointer.
    expect(scene.skipPointerMovePicking).toBe(true);
  });

  it("frees the scene, the engine and its context on dispose", () => {
    const before = EngineStore.Instances.length;
    const { stage, engine } = open();
    const scene = engine.scenes[0];

    stage.dispose();

    expect(scene.isDisposed).toBe(true);
    expect(engine.isDisposed).toBe(true);
    expect(EngineStore.Instances).toHaveLength(before);
    // Disposing twice is harmless, and nothing happens after.
    expect(() => stage.dispose()).not.toThrow();
    expect(() => stage.update(view({ phase: "finished" }))).not.toThrow();
  });

  it("leaves nothing behind when the Live screen is opened and left again and again", () => {
    const before = EngineStore.Instances.length;
    for (let visit = 0; visit < 5; visit += 1) {
      const { stage, engine } = open();
      stage.dispose();
      expect(engine.isDisposed).toBe(true);
    }
    expect(EngineStore.Instances).toHaveLength(before);
  });

  it("runs a frame loop while a round is played, and only while it is on screen", async () => {
    const { stage, engine } = open();

    await vi.waitFor(() => expect(engine.activeRenderLoops).toHaveLength(1));

    stage.setRunning(false);
    expect(engine.activeRenderLoops).toHaveLength(0);

    stage.setRunning(true);
    expect(engine.activeRenderLoops).toHaveLength(1);
  });

  it("draws no loop under reduced motion, nor when nothing moves", async () => {
    const reduced = open({ reducedMotion: true });
    const still = open({ view: view({ round: null, phase: null }) });
    const loop = open();
    await vi.waitFor(() =>
      expect(loop.engine.activeRenderLoops).toHaveLength(1),
    );

    expect(reduced.engine.activeRenderLoops).toHaveLength(0);
    expect(still.engine.activeRenderLoops).toHaveLength(0);

    loop.stage.setReducedMotion(true);
    expect(loop.engine.activeRenderLoops).toHaveLength(0);
  });

  it("recolors the scene when the theme changes", () => {
    const { stage, engine } = open();
    const desk = material(engine, "desk");
    const light = desk.diffuseColor.clone();

    stage.setPalette(DARK);

    expect(desk.diffuseColor.equals(light)).toBe(false);
    expect(material(engine, "hoodie-blue").diffuseColor.toHexString()).toBe(
      "#7C9CFF",
    );
  });

  it("follows the view: the beacon says whether a fault is active", async () => {
    const { stage, engine, onError } = open({ reducedMotion: true });
    const colors = sceneColors(LIGHT);
    const beacon = () => material(engine, "beacon").emissiveColor;
    const frame = () =>
      new Promise((done) => requestAnimationFrame(() => done(undefined)));
    await vi.waitFor(() => expect(engine.scenes[0].isReady()).toBe(true));
    await frame();

    // In progress, attacked: amber.
    expect(beacon().r).toBeCloseTo(colors.fault.r, 2);
    expect(beacon().g).toBeCloseTo(colors.fault.g, 2);

    stage.update(view({ phase: "finished", winner: "blue" }));
    await frame();

    // Over: green again.
    expect(beacon().r).toBeCloseTo(colors.healthy.r, 2);
    expect(beacon().g).toBeCloseTo(colors.healthy.g, 2);
    expect(onError).not.toHaveBeenCalled();
  });
});
