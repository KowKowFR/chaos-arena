import { describe, expect, it } from "vitest";
import type { HeroPose } from "./pose.ts";
import {
  CHEER_BOUNCE_MS,
  FLASH_MS,
  POSE_BLEND_MS,
  blendJoints,
  flashLevel,
  ledLevel,
  poseJoints,
  poseMoves,
  sameJoints,
} from "./rig.ts";

const POSES: HeroPose[] = ["idle", "typing", "cheer", "slump"];

describe("poseJoints", () => {
  it.each(POSES)("holds %s still without motion, whatever the time", (pose) => {
    const at = (time: number) => poseJoints(pose, time, 0, 0.3, false);
    expect(at(0)).toEqual(at(1234));
    expect(at(0)).toEqual(at(98_765));
  });

  it("tells the poses apart by their silhouette", () => {
    const rest = (pose: HeroPose) => poseJoints(pose, 0, 0, 0, false);

    // Typing leans in, hands forward on the keys; cheering raises the arms;
    // slumping drops the head.
    expect(rest("typing").lean).toBeGreaterThan(rest("idle").lean);
    expect(rest("typing").elbow[0]).toBeGreaterThan(rest("idle").elbow[0]);
    expect(rest("cheer").shoulder[0]).toBeGreaterThan(Math.PI * 0.75);
    expect(rest("cheer").shoulder[1]).toBeGreaterThan(Math.PI * 0.75);
    expect(rest("slump").nod).toBeGreaterThan(rest("idle").nod);
    expect(rest("slump").shoulder[0]).toBeLessThan(rest("idle").shoulder[0]);
  });

  it("types with the two hands out of step", () => {
    const samples = Array.from({ length: 12 }, (_, step) =>
      poseJoints("typing", step * 25, 0, 0, true),
    );
    const elbows = samples.map((joints) => joints.elbow);
    // The hands move...
    expect(
      new Set(elbows.map((elbow) => elbow[0].toFixed(3))).size,
    ).toBeGreaterThan(4);
    // ...and not together.
    expect(
      elbows.some(([first, second]) => Math.abs(first - second) > 0.02),
    ).toBe(true);
  });

  it("breathes when idle, slightly", () => {
    const still = poseJoints("idle", 0, 0, 0, false);
    const breaths = Array.from({ length: 20 }, (_, step) =>
      poseJoints("idle", step * 300, 0, 0, true),
    );
    for (const joints of breaths) {
      expect(Math.abs(joints.lift - still.lift)).toBeLessThan(0.0061);
      expect(Math.abs(joints.lean - still.lean)).toBeLessThan(0.0121);
    }
    expect(
      new Set(breaths.map((joints) => joints.lift.toFixed(4))).size,
    ).toBeGreaterThan(5);
  });

  it("bounces a winner for a moment after the round ends, then holds", () => {
    const since = 10_000;
    const held = poseJoints("cheer", since, since, 0, false);
    const bouncing = Array.from({ length: 10 }, (_, step) =>
      poseJoints("cheer", since + 100 + step * 97, since, 0, true),
    );
    expect(bouncing.some((joints) => joints.lift > held.lift + 0.01)).toBe(
      true,
    );
    expect(
      poseJoints("cheer", since + CHEER_BOUNCE_MS + 1, since, 0, true),
    ).toEqual(held);
  });

  it("offsets the cycles of each hacker", () => {
    expect(poseJoints("typing", 1000, 0, 0, true)).not.toEqual(
      poseJoints("typing", 1000, 0, 0.37, true),
    );
  });
});

describe("poseMoves", () => {
  it("is true while a pose keeps moving by itself", () => {
    expect(poseMoves("idle", 5000, 0)).toBe(true);
    expect(poseMoves("typing", 5000, 0)).toBe(true);
    expect(poseMoves("slump", 5000, 0)).toBe(false);
    expect(poseMoves("cheer", 1000, 0)).toBe(true);
    expect(poseMoves("cheer", CHEER_BOUNCE_MS, 0)).toBe(false);
  });
});

describe("blendJoints", () => {
  const from = poseJoints("idle", 0, 0, 0, false);
  const to = poseJoints("cheer", 0, 0, 0, false);

  it("moves part of the way in one frame, all of it in the end", () => {
    const step = blendJoints(from, to, 33);
    expect(step.shoulder[0]).toBeGreaterThan(from.shoulder[0]);
    expect(step.shoulder[0]).toBeLessThan(to.shoulder[0]);
    expect(sameJoints(blendJoints(from, to, Infinity), to)).toBe(true);
    expect(sameJoints(blendJoints(from, to, 40 * POSE_BLEND_MS), to)).toBe(
      true,
    );
  });

  it("stays put without time", () => {
    expect(blendJoints(from, to, 0)).toEqual(from);
  });
});

describe("sameJoints", () => {
  it("compares every joint", () => {
    const joints = poseJoints("typing", 0, 0, 0, false);
    expect(sameJoints(joints, { ...joints })).toBe(true);
    expect(sameJoints(joints, { ...joints, elbow: [joints.elbow[0], 0] })).toBe(
      false,
    );
    expect(sameJoints(joints, { ...joints, lift: 0.5 })).toBe(false);
  });
});

describe("flashLevel", () => {
  it("is full when the attack lands and fades out by the end of the flash", () => {
    expect(flashLevel(0)).toBe(1);
    expect(flashLevel(FLASH_MS / 2)).toBeCloseTo(0.25);
    expect(flashLevel(FLASH_MS)).toBe(0);
    expect(flashLevel(-1)).toBe(0);
    expect(flashLevel(Infinity)).toBe(0);
  });
});

describe("ledLevel", () => {
  it("blinks each light between 55 % and 100 %, the same way every time", () => {
    for (let index = 0; index < 49; index += 1) {
      for (let time = 0; time < 3000; time += 137) {
        const level = ledLevel(index, time);
        expect(level).toBeGreaterThanOrEqual(0.55);
        expect(level).toBeLessThanOrEqual(1);
        expect(ledLevel(index, time)).toBe(level);
      }
    }
  });

  it("does not blink all the lights together", () => {
    const now = Array.from({ length: 42 }, (_, index) => ledLevel(index, 1234));
    expect(new Set(now.map((level) => level.toFixed(2))).size).toBeGreaterThan(
      5,
    );
  });
});
