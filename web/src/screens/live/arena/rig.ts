/**
 * The motion of the arena as numbers: the joints of a hacker for each pose,
 * and the levels of the lights over time. Pure functions of time, so they
 * are tested without a scene; `stage.ts` applies them to the meshes.
 *
 * Angles are in radians. A hacker faces +X in its own frame: a positive
 * lean bends the torso forward, a positive shoulder angle swings the arm
 * forward and up from hanging straight down (π: straight up), a positive
 * elbow angle bends the forearm forward from the line of the upper arm.
 */
import { settle } from "./lead.ts";
import type { HeroPose } from "./pose.ts";

export type Joints = {
  /** Torso pitch at the hip, forward when positive. */
  lean: number;
  /** Torso raised by this many metres: breathing, bouncing. */
  lift: number;
  /** Head pitch at the neck, down when positive. */
  nod: number;
  /** Arm swing at each shoulder: the arm on the hacker's +Z side, then −Z. */
  shoulder: [number, number];
  /** Forearm bend at each elbow. */
  elbow: [number, number];
  /** Arm raised sideways, away from the body. */
  spread: [number, number];
};

/** Typing: about six strokes a second per hand, the hands alternating. */
export const TYPING_HZ = 6.5;

/** A winner bounces for this long, then holds its arms up. */
export const CHEER_BOUNCE_MS = 2600;

/** Time constant of the blend from one pose to the next. */
export const POSE_BLEND_MS = 140;

const REST: Record<HeroPose, Joints> = {
  // Upright, slightly back, hands on the lap.
  idle: {
    lean: -0.06,
    lift: 0,
    nod: 0.06,
    shoulder: [0.3, 0.3],
    elbow: [0.85, 0.85],
    spread: [0, 0],
  },
  // Leaning in, forearms level, hands on the keyboard.
  typing: {
    lean: 0.14,
    lift: 0,
    nod: 0.14,
    shoulder: [0.35, 0.35],
    elbow: [1.12, 1.12],
    spread: [0, 0],
  },
  // Both arms up in a V, chin up.
  cheer: {
    lean: -0.08,
    lift: 0.01,
    nod: -0.12,
    shoulder: [2.7, 2.7],
    elbow: [0.25, 0.25],
    spread: [0.32, 0.32],
  },
  // Sunk in the chair, head down, arms hanging.
  slump: {
    lean: -0.1,
    lift: -0.03,
    nod: 0.5,
    shoulder: [0.06, 0.06],
    elbow: [0.12, 0.12],
    spread: [0, 0],
  },
};

const TAU = Math.PI * 2;

/**
 * The joints of a hacker in `pose` at `timeMs`, the pose having started at
 * `sinceMs`. `offset` shifts the hacker's cycles so the two do not move in
 * step. Without `motion` (reduced motion, or a still frame) the pose is
 * held, with no breathing, typing or bouncing.
 */
export function poseJoints(
  pose: HeroPose,
  timeMs: number,
  sinceMs: number,
  offset: number,
  motion: boolean,
): Joints {
  const rest = REST[pose];
  const joints: Joints = {
    ...rest,
    shoulder: [...rest.shoulder],
    elbow: [...rest.elbow],
    spread: [...rest.spread],
  };
  if (!motion) {
    return joints;
  }
  const s = timeMs / 1000 + offset;
  switch (pose) {
    case "idle": {
      const breath = Math.sin(TAU * 0.22 * s);
      joints.lift += 0.006 * breath;
      joints.lean += 0.012 * breath;
      joints.nod += 0.025 * Math.sin(TAU * 0.13 * s + 1);
      break;
    }
    case "typing": {
      // Two hands out of phase, each stroke a little irregular.
      for (const hand of [0, 1] as const) {
        const phase = TAU * TYPING_HZ * s + hand * Math.PI;
        const stroke = Math.sin(phase) + 0.35 * Math.sin(2.7 * phase + hand);
        joints.elbow[hand] += 0.07 * stroke;
        joints.shoulder[hand] += 0.025 * Math.sin(phase * 0.5 + hand);
      }
      joints.nod += 0.03 * Math.sin(TAU * 0.7 * s);
      joints.lean += 0.015 * Math.sin(TAU * 0.35 * s);
      break;
    }
    case "cheer": {
      const since = timeMs - sinceMs;
      if (since >= 0 && since < CHEER_BOUNCE_MS) {
        const fade = 1 - since / CHEER_BOUNCE_MS;
        const beat = Math.sin((TAU * 1.7 * since) / 1000);
        joints.lift += 0.05 * Math.abs(beat) * fade;
        joints.shoulder[0] += 0.14 * beat * fade;
        joints.shoulder[1] -= 0.14 * beat * fade;
      }
      break;
    }
    case "slump":
      break;
  }
  return joints;
}

/** Whether a hacker in `pose` keeps moving at `timeMs` when motion is allowed. */
export function poseMoves(
  pose: HeroPose,
  timeMs: number,
  sinceMs: number,
): boolean {
  if (pose === "cheer") {
    return timeMs - sinceMs < CHEER_BOUNCE_MS;
  }
  return pose !== "slump";
}

/**
 * `current` moved towards `target` for `elapsedMs` (`POSE_BLEND_MS`). The
 * result equals `target` once every joint is within reach of it.
 */
export function blendJoints(
  current: Joints,
  target: Joints,
  elapsedMs: number,
): Joints {
  const to = (a: number, b: number) => settle(a, b, elapsedMs, POSE_BLEND_MS);
  return {
    lean: to(current.lean, target.lean),
    lift: to(current.lift, target.lift),
    nod: to(current.nod, target.nod),
    shoulder: [
      to(current.shoulder[0], target.shoulder[0]),
      to(current.shoulder[1], target.shoulder[1]),
    ],
    elbow: [
      to(current.elbow[0], target.elbow[0]),
      to(current.elbow[1], target.elbow[1]),
    ],
    spread: [
      to(current.spread[0], target.spread[0]),
      to(current.spread[1], target.spread[1]),
    ],
  };
}

/** Whether two sets of joints are the same. */
export function sameJoints(a: Joints, b: Joints): boolean {
  return (
    a.lean === b.lean &&
    a.lift === b.lift &&
    a.nod === b.nod &&
    a.shoulder[0] === b.shoulder[0] &&
    a.shoulder[1] === b.shoulder[1] &&
    a.elbow[0] === b.elbow[0] &&
    a.elbow[1] === b.elbow[1] &&
    a.spread[0] === b.spread[0] &&
    a.spread[1] === b.spread[1]
  );
}

/** How long the rack flashes when the attack lands. */
export const FLASH_MS = 900;

/**
 * Strength of the attack flash `sinceMs` after the attack landed: 1 at
 * once, fading out (ease-out) by {@link FLASH_MS}, 0 outside that window.
 */
export function flashLevel(sinceMs: number): number {
  if (sinceMs < 0 || sinceMs >= FLASH_MS) {
    return 0;
  }
  return (1 - sinceMs / FLASH_MS) ** 2;
}

/**
 * Brightness of the rack light `index` at `timeMs` while the round is
 * played: servers at work, each light blinking at its own pace between 55 %
 * and 100 %. Deterministic, so a frame can be drawn again identically.
 */
export function ledLevel(index: number, timeMs: number): number {
  const rate = 1.3 + ((index * 7919) % 23) / 9;
  const phase = ((index * 104729) % 97) / 97;
  const wave = Math.sin(TAU * (rate * (timeMs / 1000) + phase));
  return wave > 0.35 ? 1 : 0.55 + 0.25 * (wave + 1);
}
