/**
 * The meshes of the arena, built in a scene of a null engine: what exists,
 * how it is drawn, and the helpers that write the thin instance buffers.
 */
import { NullEngine } from "@babylonjs/core/Engines/nullEngine";
import { Matrix, Vector3 } from "@babylonjs/core/Maths/math.vector";
import type { StandardMaterial } from "@babylonjs/core/Materials/standardMaterial";
import { Scene } from "@babylonjs/core/scene";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  KEY_COUNT,
  LINE_COUNT,
  buildArena,
  writeColor,
  writeLine,
} from "./build.ts";
import { readPalette, sceneColors, type SceneColors } from "./palette.ts";

const TOKENS: Record<string, string> = {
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
};
const colors: SceneColors = sceneColors(
  readPalette((token) => TOKENS[token], false),
);

let engine: NullEngine;
let scene: Scene;

beforeEach(() => {
  engine = new NullEngine();
  scene = new Scene(engine);
});

afterEach(() => {
  scene.dispose();
  engine.dispose();
});

describe("buildArena", () => {
  it("builds the stage from primitives, without a texture", () => {
    buildArena(scene, colors);

    const names = scene.meshes.map((mesh) => mesh.name);
    for (const part of [
      "platform",
      "rack-body",
      "rack-lights",
      "beacon",
      "chair-red",
      "chair-blue",
      "desk-red",
      "desk-blue",
      "monitor-body-red",
      "screen-blue",
      "keys-red",
      "lines-blue",
      "hood-red",
      "face-blue",
    ]) {
      expect(names).toContain(part);
    }
    expect(scene.textures).toHaveLength(0);
  });

  it("draws repeated parts as thin instances, one mesh each", () => {
    const world = buildArena(scene, colors);
    const { leds, bars, strips } = world.lightLayout;

    expect(world.lights.mesh.thinInstanceCount).toBe(leds + bars + strips);
    expect(world.lights.colors).toHaveLength((leds + bars + strips) * 4);
    for (const side of ["red", "blue"] as const) {
      expect(world.hackers[side].keys.mesh.thinInstanceCount).toBe(KEY_COUNT);
      expect(world.hackers[side].lines.mesh.thinInstanceCount).toBe(LINE_COUNT);
    }
  });

  it("paints the sides with their tokens, and repaints on demand", () => {
    const world = buildArena(scene, colors);
    const hoodie = scene.getMaterialByName("hoodie-red") as StandardMaterial;
    expect(hoodie.diffuseColor.toHexString()).toBe("#BA162A");

    world.recolor({
      ...colors,
      side: { ...colors.side, red: { r: 1, g: 0, b: 0 } },
    });

    expect(hoodie.diffuseColor.toHexString()).toBe("#FF0000");
  });

  it("puts Red on the left and Blue on the right, face to face", () => {
    const world = buildArena(scene, colors);
    const x = (side: "red" | "blue") => {
      const { torso } = world.hackers[side];
      torso.computeWorldMatrix(true);
      return torso.getAbsolutePosition().x;
    };

    expect(x("red")).toBeLessThan(-1);
    expect(x("blue")).toBeGreaterThan(1);
    expect(x("red")).toBeCloseTo(-x("blue"));
  });

  it("names the points the camera must keep in view", () => {
    const world = buildArena(scene, colors);
    const xs = world.framed.map(([x]) => x);
    const ys = world.framed.map(([, y]) => y);

    expect(world.framed.length).toBeGreaterThan(20);
    // Both stations, the top of the rack and the raised hands.
    expect(Math.min(...xs)).toBeLessThan(-2.2);
    expect(Math.max(...xs)).toBeGreaterThan(2.2);
    expect(Math.max(...ys)).toBeGreaterThanOrEqual(1.8);
  });
});

describe("writeColor", () => {
  it("writes an opaque color at the place of its copy", () => {
    const buffer = new Float32Array(8).fill(9);

    writeColor(buffer, 1, { r: 0.25, g: 0.5, b: 1 });

    expect(Array.from(buffer)).toEqual([9, 9, 9, 9, 0.25, 0.5, 1, 1]);
  });
});

describe("writeLine", () => {
  const placed = (length: number, line = 0) => {
    const buffer = new Float32Array(16 * LINE_COUNT);
    writeLine(buffer, line, length);
    const matrix = Matrix.FromArray(buffer, line * 16);
    const scaling = new Vector3();
    const position = new Vector3();
    matrix.decompose(scaling, undefined, position);
    return { scaling, position };
  };

  it("makes a line as long as asked, from the same left edge", () => {
    const short = placed(0.25);
    const long = placed(1);

    expect(long.scaling.z).toBeCloseTo(4 * short.scaling.z);
    expect(short.position.z - short.scaling.z / 2).toBeCloseTo(
      long.position.z - long.scaling.z / 2,
    );
  });

  it("puts each line below the previous one, and keeps the length in range", () => {
    expect(placed(0.5, 3).position.y).toBeLessThan(placed(0.5, 2).position.y);
    expect(placed(2).scaling.z).toBeCloseTo(placed(1).scaling.z);
    expect(placed(-1).scaling.z).toBeGreaterThan(0);
  });
});
