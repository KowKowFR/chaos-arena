/**
 * The body of a fighter as numbers, for each move of each sport: pure
 * functions of time, so they are tested without a scene (`stage.ts` applies
 * them to the meshes).
 *
 * A fighter faces +X in its own frame. Angles are in radians:
 * - `shoulder`: the arm swings forward and up from hanging straight down
 *   (π/2: level, pointing forward; π: straight up);
 * - `elbow`: the forearm bends forward from the line of the upper arm;
 * - `spread`: the arm rises sideways, away from the body;
 * - `hip`: the thigh swings forward from hanging straight down;
 * - `knee`: the shin bends backward from the line of the thigh;
 * - `lean`: the torso bends forward at the hips;
 * - `fall`: the whole body tips backward, from standing (0) to lying (1).
 * Index 0 of a pair is the front limb (towards the opponent), 1 the back.
 */
import type { Move, Sport } from "./story.ts";

export type Body = {
  /** Step forward (towards the opponent) in metres; negative: backward. */
  x: number;
  /** Height of the hips above rest, in metres: bounce, jump. */
  y: number;
  fall: number;
  lean: number;
  /** Head pitch, down when positive. */
  nod: number;
  shoulder: [number, number];
  elbow: [number, number];
  spread: [number, number];
  hip: [number, number];
  knee: [number, number];
};

const TAU = Math.PI * 2;

/** 0 → 1 → 0 once per `period` seconds, quick out and slower back. */
function strike(seconds: number, period: number, offset = 0): number {
  const phase = ((((seconds + offset) / period) % 1) + 1) % 1;
  if (phase < 0.18) {
    return phase / 0.18;
  }
  if (phase < 0.45) {
    return 1 - (phase - 0.18) / 0.27;
  }
  return 0;
}

function base(): Body {
  return {
    x: 0,
    y: 0,
    fall: 0,
    lean: 0.05,
    nod: 0.05,
    shoulder: [0.15, 0.15],
    elbow: [0.25, 0.25],
    spread: [0.08, 0.08],
    hip: [0.05, -0.05],
    knee: [0.08, 0.08],
  };
}

/** Fists up in front of the face, knees bent: boxing and MMA. */
function boxingGuard(s: number): Body {
  const body = base();
  body.lean = 0.12;
  body.shoulder = [1.05, 0.9];
  body.elbow = [2.1, 2.3];
  body.spread = [0.18, 0.2];
  body.hip = [0.3, -0.25];
  body.knee = [0.35, 0.3];
  body.y = 0.025 * Math.sin(TAU * 1.6 * s) - 0.04;
  body.x = 0.04 * Math.sin(TAU * 0.5 * s);
  return body;
}

/** Sword arm forward, back arm raised, deep knees: fencing. */
function fencingGuard(s: number): Body {
  const body = base();
  body.lean = 0.02;
  body.shoulder = [1.25, 2.3];
  body.elbow = [0.35, 1.3];
  body.spread = [0.05, 0.5];
  body.hip = [0.55, -0.45];
  body.knee = [0.6, 0.35];
  body.y = -0.09 + 0.015 * Math.sin(TAU * 1.2 * s);
  body.x = 0.06 * Math.sin(TAU * 0.7 * s);
  return body;
}

/** Running on the spot, a hurdle cleared now and then. */
function running(s: number, speed: number): Body {
  const body = base();
  const stride = TAU * speed * s;
  body.lean = 0.3;
  body.shoulder = [0.9 * Math.sin(stride), -0.9 * Math.sin(stride)];
  body.elbow = [1.4, 1.4];
  body.hip = [0.8 * Math.sin(stride + Math.PI), 0.8 * Math.sin(stride)];
  body.knee = [
    0.6 + 0.6 * Math.max(0, Math.sin(stride)),
    0.6 + 0.6 * Math.max(0, Math.sin(stride + Math.PI)),
  ];
  body.y = 0.04 * Math.abs(Math.sin(stride));
  const jump = strike(s, 1.6);
  if (jump > 0) {
    body.y += 0.32 * jump;
    body.hip[0] = 1.5 * jump + body.hip[0] * (1 - jump);
    body.knee[0] = 0.1 * jump + body.knee[0] * (1 - jump);
  }
  return body;
}

/** Club held low in both hands, a swing now and then: golf. */
function golf(s: number, swinging: boolean): Body {
  const body = base();
  body.lean = 0.35;
  body.nod = 0.35;
  body.hip = [0.15, -0.15];
  body.knee = [0.2, 0.2];
  body.spread = [0.05, 0.05];
  body.elbow = [0.2, 0.2];
  const swing = swinging
    ? Math.sin(TAU * 0.45 * s)
    : 0.05 * Math.sin(TAU * 0.3 * s);
  body.shoulder = [0.25 + 1.4 * swing, 0.25 + 1.4 * swing];
  return body;
}

function guardOf(sport: Sport, s: number): Body {
  switch (sport) {
    case "fencing":
      return fencingGuard(s);
    case "hurdles":
      return running(s, 1.1);
    case "golf":
      return golf(s, false);
    default:
      return boxingGuard(s);
  }
}

function attackOf(sport: Sport, s: number, strong: boolean): Body {
  const period = strong ? 0.7 : 0.9;
  switch (sport) {
    case "fencing": {
      // A lunge: the front leg reaches out, the sword arm straightens.
      const body = fencingGuard(s);
      const k = strike(s, period * 1.4);
      body.x += 0.55 * k;
      body.hip[0] += 0.75 * k;
      body.knee[0] -= 0.35 * k;
      body.hip[1] -= 0.35 * k;
      body.knee[1] -= 0.3 * k;
      body.shoulder[0] += 0.3 * k;
      body.elbow[0] -= 0.3 * k;
      body.y -= 0.08 * k;
      return body;
    }
    case "mma": {
      // A punch, then a front kick.
      const body = boxingGuard(s);
      const punch = strike(s, period * 2);
      const kick = strike(s, period * 2, period);
      body.shoulder[0] += 0.55 * punch;
      body.elbow[0] -= 1.9 * punch;
      body.x += 0.18 * punch + 0.1 * kick;
      body.hip[1] += 1.9 * kick;
      body.knee[1] -= 0.3 * kick;
      body.lean -= 0.25 * kick;
      return body;
    }
    case "hurdles":
      return running(s, strong ? 1.6 : 1.4);
    case "golf":
      return golf(s, true);
    default: {
      // Boxing: a jab of the front hand, then a cross of the back hand.
      const body = boxingGuard(s);
      const jab = strike(s, period * 2);
      const cross = strike(s, period * 2, period);
      body.shoulder[0] += 0.5 * jab;
      body.elbow[0] -= 1.9 * jab;
      body.shoulder[1] += 0.65 * cross;
      body.elbow[1] -= 2.1 * cross;
      body.x += 0.15 * jab + 0.2 * cross;
      body.lean += 0.12 * cross;
      return body;
    }
  }
}

/** Rocked back by a blow, again and again, then back on guard. */
function hitOf(sport: Sport, s: number): Body {
  const body = guardOf(sport, s);
  const blow = strike(s, 1.1, 0.12);
  body.lean -= 0.45 * blow;
  body.nod -= 0.4 * blow;
  body.x -= 0.22 * blow;
  body.spread = [body.spread[0] + 0.5 * blow, body.spread[1] + 0.5 * blow];
  body.elbow = [
    body.elbow[0] * (1 - 0.6 * blow),
    body.elbow[1] * (1 - 0.6 * blow),
  ];
  return body;
}

/** Feints: on guard, stepping in and out, head moving. */
function searchOf(sport: Sport, s: number): Body {
  const body = guardOf(sport, s);
  if (sport === "hurdles" || sport === "golf") {
    body.nod += 0.15 * Math.sin(TAU * 0.8 * s);
    return body;
  }
  body.x += 0.12 * Math.sin(TAU * 0.9 * s);
  body.nod += 0.12 * Math.sin(TAU * 1.3 * s);
  body.lean += 0.06 * Math.sin(TAU * 0.9 * s + 1);
  return body;
}

/** Tipping over backward for 0.8 s, then lying still. */
function downOf(sinceS: number): Body {
  const body = base();
  const k = Math.min(1, Math.max(0, sinceS / 0.8));
  const eased = 1 - (1 - k) ** 3;
  body.fall = eased;
  body.x = -0.25 * eased;
  body.shoulder = [0.4 + 2 * eased, 0.4 + 2 * eased];
  body.spread = [0.6 * eased, 0.6 * eased];
  body.hip = [0.2 * eased, 0.1];
  body.knee = [0.5 * eased, 0.1];
  return body;
}

/** Both arms up, bouncing. */
function winOf(s: number): Body {
  const body = base();
  body.lean = -0.05;
  body.nod = -0.2;
  body.shoulder = [2.8, 2.8];
  body.elbow = [0.2, 0.2];
  body.spread = [0.45, 0.45];
  body.y = 0.08 * Math.abs(Math.sin(TAU * 0.9 * s));
  return body;
}

/** Standing, arms down, breathing. */
function idleOf(s: number): Body {
  const body = base();
  body.y = 0.008 * Math.sin(TAU * 0.25 * s);
  return body;
}

/**
 * The body of a fighter doing `move` in `sport` at `timeMs`, the move having
 * started at `sinceMs`. `offset` shifts its cycles so the two fighters are
 * not in step. Without `motion` the first frame of the move is held, a
 * knockdown already on the floor.
 */
export function bodyOf(
  sport: Sport,
  move: Move,
  timeMs: number,
  sinceMs: number,
  offset: number,
  motion: boolean,
): Body {
  const s = motion ? timeMs / 1000 + offset : 0;
  const since = motion ? (timeMs - sinceMs) / 1000 : Infinity;
  switch (move) {
    case "guard":
      return guardOf(sport, s);
    case "search":
      return searchOf(sport, s);
    case "attack":
      return attackOf(sport, s, false);
    case "counter":
      return attackOf(sport, s, true);
    case "hit":
      return hitOf(sport, s);
    case "down":
      return downOf(since);
    case "win":
      return winOf(s);
    case "idle":
      return idleOf(s);
  }
}

/** `current` moved towards `target`, `elapsedMs` later (time constant 120 ms). */
export function blendBody(
  current: Body,
  target: Body,
  elapsedMs: number,
): Body {
  const k = 1 - Math.exp(-elapsedMs / 120);
  const to = (a: number, b: number) => a + (b - a) * k;
  const pair = (a: [number, number], b: [number, number]): [number, number] => [
    to(a[0], b[0]),
    to(a[1], b[1]),
  ];
  return {
    x: to(current.x, target.x),
    y: to(current.y, target.y),
    fall: to(current.fall, target.fall),
    lean: to(current.lean, target.lean),
    nod: to(current.nod, target.nod),
    shoulder: pair(current.shoulder, target.shoulder),
    elbow: pair(current.elbow, target.elbow),
    spread: pair(current.spread, target.spread),
    hip: pair(current.hip, target.hip),
    knee: pair(current.knee, target.knee),
  };
}
