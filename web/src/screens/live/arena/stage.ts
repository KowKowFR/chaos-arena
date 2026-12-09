/**
 * The 3D arena on a canvas: the Babylon.js engine and scene, what changes
 * them, and when they are drawn.
 *
 * # Drawing as little as possible
 *
 * - Frames are drawn only while something moves, at `MAX_FPS` at most
 *   (framing.ts): the hackers while a round is played, the color of the rack
 *   while it eases, a reaction while it plays. Once everything has settled,
 *   the loop stops and a change draws one frame.
 * - Nothing is drawn while the canvas is off screen or the tab is hidden
 *   (`setRunning(false)`); one frame catches up when it is back.
 * - With reduced motion nothing moves by itself: each change is drawn once,
 *   in its final state.
 * - The pixel ratio is capped (`hardwareScaling`), nothing is picked, the
 *   furniture's world matrices, the materials and the list of active meshes
 *   are frozen once the scene is ready, and repeated parts are thin
 *   instances.
 *
 * `dispose` releases the scene, the engine and its WebGL context.
 */
import type { Side } from "../../../types/index.ts";
import {
  Color4,
  Logger,
  Scene,
  TargetCamera,
  ThinEngine,
  Vector3,
  type AbstractEngine,
} from "./babylon.ts";
import {
  KEY_COUNT,
  LINE_COUNT,
  buildArena,
  writeColor,
  writeLine,
  type ArenaWorld,
  type HackerRig,
} from "./build.ts";
import { mixOklab, rackLight, scale, type Rgb } from "./color.ts";
import {
  CAMERA_FOV,
  fitDistance,
  frameDue,
  hardwareScaling,
  type Point,
} from "./framing.ts";
import { settle } from "./lead.ts";
import {
  sceneColors,
  samePalette,
  type ArenaPalette,
  type SceneColors,
} from "./palette.ts";
import {
  blendJoints,
  flashLevel,
  ledLevel,
  poseJoints,
  poseMoves,
  sameJoints,
  type Joints,
} from "./rig.ts";
import { arenaReactions, sameView, type ArenaView } from "./view.ts";

export type StageOptions = {
  view: ArenaView;
  palette: ArenaPalette;
  reducedMotion: boolean;
  /** Whether the canvas is on screen in a visible tab. */
  running: boolean;
  /** Called once if drawing fails after the stage was created. */
  onError: (error: unknown) => void;
  /** Creates the engine: WebGL in the app, a null engine in tests. */
  createEngine?: (canvas: HTMLCanvasElement) => AbstractEngine;
};

export type ArenaStage = {
  update(view: ArenaView): void;
  setPalette(palette: ArenaPalette): void;
  setReducedMotion(reduced: boolean): void;
  setRunning(running: boolean): void;
  /** The canvas changed size, or the screen its pixel ratio. */
  resize(): void;
  dispose(): void;
};

/** How long the wave of the attack runs over the floor. */
const WAVE_MS = 1100;

/** One turn of the dashed ring, as the ring of the animated logo mark. */
const RING_TURN_MS = 22_000;

/** Typing: time between two keystrokes, and how fast a pressed key fades. */
const STROKE_MS = 85;
const KEY_FADE_MS = 160;

/** Typing: a new line of code on the screen this often. */
const LINE_MS = 420;

/** What the camera looks at, and the direction it looks from: a little above. */
const TARGET: Point = [0, 0.8, 0.05];
const VIEW_FROM: Point = [0, 0.42, -1];

/** The two hackers do not breathe or type in step. */
const OFFSET: Record<Side, number> = { red: 0, blue: 0.37 };

const SIDES = ["red", "blue"] as const;

/** The WebGL engine of the app: light, and never in the way of the page. */
function createWebGLEngine(canvas: HTMLCanvasElement): AbstractEngine {
  return new ThinEngine(canvas, true, {
    alpha: true,
    premultipliedAlpha: true,
    stencil: false,
    // A machine that can only draw in software shows the still picture
    // instead of burning its processor.
    failIfMajorPerformanceCaveat: true,
    powerPreference: "low-power",
    // Gives the context back to the browser on dispose: leaving and
    // reopening the screen never piles contexts up.
    loseContextOnDispose: true,
    // Touch scrolls the page over the canvas, and the canvas is not a
    // focus stop: there is nothing to interact with.
    doNotHandleTouchAction: true,
    canvasTabIndex: -1,
  });
}

type LineState = { lengths: number[]; next: number };

/** The arena drawn on `canvas`. */
export function createArenaStage(
  canvas: HTMLCanvasElement,
  options: StageOptions,
): ArenaStage {
  // Warnings and errors only: no version banner in the console.
  Logger.LogLevels = Logger.WarningLogLevel | Logger.ErrorLogLevel;

  const engine = (options.createEngine ?? createWebGLEngine)(canvas);
  const scene = new Scene(engine);
  // Nothing in the arena reacts to the pointer: no picking, no listener.
  scene.skipPointerMovePicking = true;
  scene.skipPointerDownPicking = true;
  scene.skipPointerUpPicking = true;
  scene.detachControl();
  canvas.removeAttribute("tabindex");
  // Everything is always in view, and nothing needs these systems.
  scene.skipFrustumClipping = true;
  scene.fogEnabled = false;
  scene.shadowsEnabled = false;
  scene.particlesEnabled = false;
  scene.spritesEnabled = false;
  scene.lensFlaresEnabled = false;
  scene.postProcessesEnabled = false;
  scene.collisionsEnabled = false;
  // A transparent canvas: the card shows through, in either theme.
  scene.clearColor = new Color4(0, 0, 0, 0);

  const target = new Vector3(...TARGET);
  const from = new Vector3(...VIEW_FROM).normalize();
  const camera = new TargetCamera("camera", target.clone(), scene);
  camera.fov = CAMERA_FOV;
  camera.minZ = 1;
  camera.maxZ = 40;

  let colors: SceneColors = sceneColors(options.palette);
  let palette = options.palette;
  const world: ArenaWorld = buildArena(scene, colors);

  let view = options.view;
  let reduced = options.reducedMotion;
  let running = options.running;
  let disposed = false;
  let ready = false;
  let looping = false;
  let lastFrame = 0;
  let stillRequest = 0;
  let refreeze = false;
  let failed = false;

  const start = performance.now();
  let shownMix = view.mix;
  let attackAt = -Infinity;
  let ringAngle = 0;
  const poseSince: Record<Side, number> = { red: start, blue: start };
  const joints: Record<Side, Joints> = {
    red: poseJoints(view.poses.red, start, start, OFFSET.red, false),
    blue: poseJoints(view.poses.blue, start, start, OFFSET.blue, false),
  };
  const keyGlow: Record<Side, Float32Array> = {
    red: new Float32Array(KEY_COUNT),
    blue: new Float32Array(KEY_COUNT),
  };
  const nextStroke: Record<Side, number> = { red: 0, blue: 0 };
  const lines: Record<Side, LineState> = {
    red: { lengths: initialLines(1), next: 0 },
    blue: { lengths: initialLines(2), next: 0 },
  };

  /** A round is being played: the scene is alive. */
  const playing = () =>
    view.round !== null && view.phase !== null && view.phase !== "finished";

  /** Whether `side` moves by itself at `now`. */
  const jointsMove = (side: Side, now: number) =>
    !reduced &&
    (view.poses[side] === "cheer"
      ? poseMoves("cheer", now, poseSince[side])
      : playing() && poseMoves(view.poses[side], now, poseSince[side]));

  const targetJoints = (side: Side, now: number) =>
    poseJoints(
      view.poses[side],
      now,
      poseSince[side],
      OFFSET[side],
      jointsMove(side, now),
    );

  /** Whether anything still moves at `now`: then the loop runs. */
  function animating(now: number): boolean {
    if (reduced) {
      return false;
    }
    if (playing() || shownMix !== view.mix || now - attackAt < WAVE_MS) {
      return true;
    }
    return SIDES.some(
      (side) =>
        jointsMove(side, now) ||
        !sameJoints(joints[side], targetJoints(side, now)) ||
        keyGlow[side].some((glow) => glow > 0),
    );
  }

  function applyJoints(rig: HackerRig, pose: Joints): void {
    rig.torso.rotation.z = -pose.lean;
    rig.torso.position.y = 0.56 + pose.lift;
    rig.neck.rotation.z = -pose.nod;
    for (const arm of [0, 1] as const) {
      rig.shoulders[arm].rotation.z = pose.shoulder[arm];
      rig.shoulders[arm].rotation.x =
        arm === 0 ? pose.spread[0] : -pose.spread[1];
      rig.elbows[arm].rotation.z = pose.elbow[arm];
    }
  }

  /** Keys light up in the side's color as they are struck, then fade. */
  function drawKeys(side: Side, now: number, elapsed: number): void {
    const glow = keyGlow[side];
    const fade = Math.exp(-elapsed / KEY_FADE_MS);
    for (let key = 0; key < KEY_COUNT; key += 1) {
      glow[key] = glow[key] * fade < 0.02 ? 0 : glow[key] * fade;
    }
    if (typing(side) && now >= nextStroke[side]) {
      glow[Math.floor(Math.random() * KEY_COUNT)] = 1;
      nextStroke[side] = now + STROKE_MS * (0.6 + Math.random() * 0.8);
    }
    const { colors: buffer, mesh } = world.hackers[side].keys;
    for (let key = 0; key < KEY_COUNT; key += 1) {
      writeColor(
        buffer,
        key,
        glow[key] === 0
          ? colors.key
          : mixOklab(colors.key, colors.side[side], glow[key]),
      );
    }
    mesh.thinInstanceBufferUpdated("color");
  }

  /**
   * Lines of code scroll up the screen as the hacker types, the newest in
   * the side's color. Abstract bars: no text, nothing of what a side wrote.
   */
  function drawLines(side: Side, now: number): void {
    const state = lines[side];
    const { matrices, colors: buffer, mesh } = world.hackers[side].lines;
    const active = typing(side);
    if (active && now >= state.next) {
      state.lengths.shift();
      state.lengths.push(0.15 + Math.random() * 0.8);
      state.next = now + LINE_MS * (0.7 + Math.random() * 0.6);
      state.lengths.forEach((length, line) =>
        writeLine(matrices, line, length),
      );
      mesh.thinInstanceBufferUpdated("matrix");
    }
    const bright = colors.side[side];
    const dim = mixOklab(colors.screen, bright, 0.55);
    for (let line = 0; line < LINE_COUNT; line += 1) {
      writeColor(
        buffer,
        line,
        active && line === LINE_COUNT - 1 ? bright : dim,
      );
    }
    mesh.thinInstanceBufferUpdated("color");
  }

  /** Whether `side` types: its pose, while motion is allowed. */
  const typing = (side: Side) => view.poses[side] === "typing" && !reduced;

  function lightsColor(now: number): void {
    const lead = rackLight(shownMix, {
      neutral: colors.neutralLight,
      red: colors.side.red,
      blue: colors.side.blue,
    });
    const flash = reduced ? 0 : flashLevel(now - attackAt);
    const hot = mixOklab(colors.side.red, colors.neutralLight, 0.35);
    const alive = playing() && !reduced;
    const { colors: buffer, mesh } = world.lights;
    const { leds, bars, strips } = world.lightLayout;
    for (let index = 0; index < leds + bars + strips; index += 1) {
      const level =
        index >= leds + bars ? 1 : alive ? ledLevel(index, now) : 0.85;
      const base: Rgb = scale(lead, level);
      writeColor(buffer, index, flash > 0 ? mixOklab(base, hot, flash) : base);
    }
    mesh.thinInstanceBufferUpdated("color");

    // The glow around the rack: the leader's own color, stronger as the
    // lead grows, none when level; red-hot while the attack flashes.
    const leader = shownMix < 0 ? colors.side.red : colors.side.blue;
    const glow = flash > 0 ? mixOklab(leader, hot, flash) : leader;
    world.glow.emissiveColor.copyFromFloats(glow.r, glow.g, glow.b);
    world.glow.alpha = Math.min(0.9, 0.85 * Math.abs(shownMix) + 0.6 * flash);

    const beacon =
      view.health === "fault" || view.health === "recovering"
        ? colors.fault
        : view.health === "healthy"
          ? colors.healthy
          : mixOklab(colors.neutralLight, colors.rack, 0.5);
    // While the fault is active, the beacon pulses about once a second.
    const pulse =
      view.health === "fault" && alive
        ? 0.7 + 0.3 * Math.max(0, Math.sin((now / 1000) * Math.PI * 2 * 1.1))
        : 1;
    world.beacon.emissiveColor.copyFromFloats(
      beacon.r * pulse,
      beacon.g * pulse,
      beacon.b * pulse,
    );

    const since = now - attackAt;
    if (!reduced && since >= 0 && since < WAVE_MS) {
      const progress = since / WAVE_MS;
      const radius = 0.7 + 3.0 * (1 - (1 - progress) ** 2);
      world.wave.scaling.set(radius * 2, 1, radius * 2);
      world.waveMaterial.emissiveColor.copyFromFloats(hot.r, hot.g, hot.b);
      world.waveMaterial.alpha = 0.85 * (1 - progress) ** 1.5;
    } else {
      world.waveMaterial.alpha = 0;
    }
  }

  /** Draws one frame at `now`, `elapsed` ms after the previous one. */
  function draw(now: number, elapsed: number): void {
    shownMix = reduced ? view.mix : settle(shownMix, view.mix, elapsed);
    lightsColor(now);
    for (const side of SIDES) {
      const target = targetJoints(side, now);
      joints[side] = reduced
        ? target
        : blendJoints(joints[side], target, elapsed);
      applyJoints(world.hackers[side], joints[side]);
      drawKeys(side, now, elapsed);
      drawLines(side, now);
    }
    if (playing() && !reduced && Number.isFinite(elapsed)) {
      ringAngle =
        (ringAngle + (elapsed / RING_TURN_MS) * Math.PI * 2) % (Math.PI * 2);
      world.ring.rotation.y = ringAngle;
    }
    scene.render();
  }

  function fail(error: unknown): void {
    if (failed) {
      return;
    }
    failed = true;
    stopLoop();
    options.onError(error);
  }

  function loop(): void {
    const now = performance.now();
    if (lastFrame !== 0 && !frameDue(now, lastFrame)) {
      return;
    }
    const elapsed = lastFrame === 0 ? 0 : Math.min(now - lastFrame, 100);
    lastFrame = now;
    try {
      draw(now, elapsed);
    } catch (error) {
      fail(error);
      return;
    }
    if (!animating(now)) {
      stopLoop();
    }
  }

  function startLoop(): void {
    if (!looping) {
      looping = true;
      lastFrame = 0;
      engine.runRenderLoop(loop);
    }
  }

  function stopLoop(): void {
    if (looping) {
      looping = false;
      engine.stopRenderLoop(loop);
    }
  }

  /** One frame in the final state, on the next animation frame. */
  function drawStill(): void {
    if (stillRequest !== 0) {
      return;
    }
    stillRequest = requestAnimationFrame(() => {
      stillRequest = 0;
      if (disposed || failed || !ready || !running) {
        return;
      }
      try {
        draw(performance.now(), Infinity);
      } catch (error) {
        fail(error);
      }
    });
  }

  /** Starts, stops or draws once, as what is on screen now requires. */
  function schedule(): void {
    if (disposed || failed || !ready) {
      return;
    }
    if (!running) {
      stopLoop();
      return;
    }
    if (animating(performance.now())) {
      startLoop();
    } else {
      stopLoop();
      drawStill();
    }
  }

  function setLights(dark: boolean): void {
    world.hemi.intensity = dark ? 0.3 : 0.33;
    world.sun.intensity = 0.32;
  }

  function frame(): void {
    engine.setHardwareScalingLevel(hardwareScaling(window.devicePixelRatio));
    engine.resize();
    const width = engine.getRenderWidth();
    const height = engine.getRenderHeight();
    const aspect = height > 0 ? width / height : 2;
    const distance = fitDistance(
      world.framed,
      TARGET,
      [from.x, from.y, from.z],
      CAMERA_FOV,
      aspect,
    );
    camera.position = target.add(from.scale(distance));
    camera.setTarget(target);
  }

  setLights(palette.dark);
  frame();
  for (const side of SIDES) {
    applyJoints(world.hackers[side], joints[side]);
  }

  scene.onAfterRenderObservable.add(() => {
    if (refreeze) {
      refreeze = false;
      world.frozen.forEach((material) => material.freeze());
    }
  });

  scene.executeWhenReady(() => {
    if (disposed) {
      return;
    }
    for (const mesh of world.still) {
      mesh.freezeWorldMatrix();
    }
    world.frozen.forEach((material) => material.freeze());
    scene.freezeActiveMeshes();
    ready = true;
    schedule();
  });

  return {
    update(next) {
      if (disposed || sameView(view, next)) {
        return;
      }
      const now = performance.now();
      const reactions = arenaReactions(view, next);
      if (reactions.newRound) {
        attackAt = -Infinity;
      }
      if (reactions.attack && !reduced) {
        attackAt = now;
      }
      for (const side of SIDES) {
        if (next.poses[side] !== view.poses[side]) {
          poseSince[side] = now;
        }
      }
      view = next;
      schedule();
    },
    setPalette(next) {
      if (disposed || samePalette(palette, next)) {
        return;
      }
      palette = next;
      colors = sceneColors(next);
      world.frozen.forEach((material) => material.unfreeze());
      world.recolor(colors);
      setLights(next.dark);
      refreeze = true;
      schedule();
    },
    setReducedMotion(next) {
      if (disposed || reduced === next) {
        return;
      }
      reduced = next;
      if (reduced) {
        attackAt = -Infinity;
      }
      schedule();
    },
    setRunning(next) {
      if (disposed || running === next) {
        return;
      }
      running = next;
      schedule();
    },
    resize() {
      if (disposed) {
        return;
      }
      frame();
      schedule();
    },
    dispose() {
      if (disposed) {
        return;
      }
      disposed = true;
      stopLoop();
      cancelAnimationFrame(stillRequest);
      scene.dispose();
      engine.dispose();
    },
  };

  function initialLines(seed: number): number[] {
    return Array.from(
      { length: LINE_COUNT },
      (_, line) => 0.2 + (((line + seed) * 37) % 60) / 100,
    );
  }
}
