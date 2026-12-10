/**
 * The fight drawn with Babylon.js: two low-poly fighters, built from boxes,
 * cylinders and spheres (no model, no texture, nothing downloaded), on the
 * floor of the sport of the round, with its props.
 *
 * The scene only applies `bodyOf` (moves.ts) to the joints: everything that
 * decides what the fighters do is in story.ts.
 */
import {
  Color3,
  Color4,
  CreateBox,
  CreateCylinder,
  CreateIcoSphere,
  DirectionalLight,
  HemisphericLight,
  Logger,
  Mesh,
  Scene,
  StandardMaterial,
  TargetCamera,
  ThinEngine,
  TransformNode,
  Vector3,
  type AbstractEngine,
} from "../screens/live/arena/babylon.ts";
import { blendBody, bodyOf, type Body } from "./moves.ts";
import type { FightBeat, Sport } from "./story.ts";
import type { Side } from "../types/index.ts";

export type FightColors = Record<Side | "floor" | "line" | "skin", string>;

export type FightStageOptions = {
  beat: FightBeat;
  colors: FightColors;
  reducedMotion: boolean;
  running: boolean;
  onError: (error: unknown) => void;
};

export type FightStage = {
  update(beat: FightBeat): void;
  setReducedMotion(reduced: boolean): void;
  setRunning(running: boolean): void;
  resize(): void;
  dispose(): void;
};

const SIDES = ["red", "blue"] as const;

/** The two fighters are not in step. */
const OFFSET: Record<Side, number> = { red: 0, blue: 0.41 };

/** Lengths of the limbs, in metres. */
const UPPER_ARM = 0.3;
const FOREARM = 0.28;
const THIGH = 0.45;
const SHIN = 0.45;
const HIP_HEIGHT = THIGH + SHIN + 0.04;

type Fighter = {
  root: TransformNode;
  mover: TransformNode;
  faller: TransformNode;
  torso: TransformNode;
  neck: TransformNode;
  shoulders: [TransformNode, TransformNode];
  elbows: [TransformNode, TransformNode];
  hips: [TransformNode, TransformNode];
  knees: [TransformNode, TransformNode];
  gloves: Mesh[];
  sword: Mesh;
  club: Mesh;
  body: Body | null;
  move: string;
  since: number;
};

type Props = Record<Sport, TransformNode>;

function color(css: string): Color3 {
  try {
    return Color3.FromHexString(css.trim());
  } catch {
    return new Color3(0.5, 0.5, 0.5);
  }
}

function material(scene: Scene, name: string, hex: string): StandardMaterial {
  const made = new StandardMaterial(name, scene);
  made.diffuseColor = color(hex);
  made.specularColor = new Color3(0.08, 0.08, 0.08);
  return made;
}

function limb(
  scene: Scene,
  name: string,
  parent: TransformNode,
  length: number,
  radius: number,
  paint: StandardMaterial,
): Mesh {
  const mesh = CreateCylinder(
    name,
    {
      height: length,
      diameterTop: radius * 2,
      diameterBottom: radius * 1.7,
      tessellation: 8,
    },
    scene,
  );
  mesh.parent = parent;
  mesh.position.y = -length / 2;
  mesh.material = paint;
  return mesh;
}

function node(
  name: string,
  scene: Scene,
  parent: TransformNode | null,
  y = 0,
  z = 0,
): TransformNode {
  const made = new TransformNode(name, scene);
  made.parent = parent;
  made.position.y = y;
  made.position.z = z;
  return made;
}

function buildFighter(scene: Scene, side: Side, colors: FightColors): Fighter {
  const paint = material(scene, `${side}-body`, colors[side]);
  const skin = material(scene, `${side}-skin`, colors.skin);
  const dark = material(scene, `${side}-dark`, colors.line);

  const root = node(`${side}-root`, scene, null);
  const mover = node(`${side}-mover`, scene, root);
  const faller = node(`${side}-faller`, scene, mover);
  const pelvis = node(`${side}-pelvis`, scene, faller, HIP_HEIGHT);

  const torso = node(`${side}-torso`, scene, pelvis);
  const chest = CreateBox(
    `${side}-chest`,
    { width: 0.24, height: 0.55, depth: 0.36 },
    scene,
  );
  chest.parent = torso;
  chest.position.y = 0.3;
  chest.material = paint;
  const neck = node(`${side}-neck`, scene, torso, 0.6);
  const head = CreateIcoSphere(
    `${side}-head`,
    { radius: 0.12, subdivisions: 2 },
    scene,
  );
  head.parent = neck;
  head.position.y = 0.12;
  head.material = skin;
  const band = CreateCylinder(
    `${side}-band`,
    { height: 0.05, diameter: 0.25, tessellation: 12 },
    scene,
  );
  band.parent = head;
  band.position.y = 0.04;
  band.material = paint;

  const shoulders: TransformNode[] = [];
  const elbows: TransformNode[] = [];
  const gloves: Mesh[] = [];
  let sword: Mesh | null = null;
  let club: Mesh | null = null;
  for (const [index, z] of [
    [0, -0.21],
    [1, 0.21],
  ] as const) {
    const shoulder = node(`${side}-shoulder${index}`, scene, torso, 0.55, z);
    limb(scene, `${side}-upper${index}`, shoulder, UPPER_ARM, 0.045, paint);
    const elbow = node(`${side}-elbow${index}`, scene, shoulder, -UPPER_ARM);
    limb(scene, `${side}-fore${index}`, elbow, FOREARM, 0.04, skin);
    const glove = CreateIcoSphere(
      `${side}-glove${index}`,
      { radius: 0.075, subdivisions: 1 },
      scene,
    );
    glove.parent = elbow;
    glove.position.y = -FOREARM - 0.03;
    glove.material = paint;
    gloves.push(glove);
    if (index === 0) {
      sword = CreateCylinder(
        `${side}-sword`,
        { height: 0.9, diameter: 0.012, tessellation: 6 },
        scene,
      );
      sword.parent = elbow;
      sword.position.y = -FOREARM - 0.45;
      sword.material = dark;
      club = CreateCylinder(
        `${side}-club`,
        { height: 0.85, diameter: 0.02, tessellation: 6 },
        scene,
      );
      club.parent = elbow;
      club.position.y = -FOREARM - 0.42;
      club.material = dark;
      const clubHead = CreateBox(
        `${side}-clubhead`,
        { width: 0.1, height: 0.04, depth: 0.04 },
        scene,
      );
      clubHead.parent = club;
      clubHead.position.y = -0.43;
      clubHead.position.x = 0.04;
      clubHead.material = dark;
    }
    shoulders.push(shoulder);
    elbows.push(elbow);
  }

  const hips: TransformNode[] = [];
  const knees: TransformNode[] = [];
  for (const [index, z] of [
    [0, -0.1],
    [1, 0.1],
  ] as const) {
    const hip = node(`${side}-hip${index}`, scene, pelvis, 0, z);
    limb(scene, `${side}-thigh${index}`, hip, THIGH, 0.06, dark);
    const knee = node(`${side}-knee${index}`, scene, hip, -THIGH);
    limb(scene, `${side}-shin${index}`, knee, SHIN, 0.05, skin);
    const foot = CreateBox(
      `${side}-foot${index}`,
      { width: 0.2, height: 0.06, depth: 0.09 },
      scene,
    );
    foot.parent = knee;
    foot.position.y = -SHIN - 0.02;
    foot.position.x = 0.05;
    foot.material = paint;
    hips.push(hip);
    knees.push(knee);
  }

  if (sword === null || club === null) {
    throw new Error("the fighter has no hands");
  }
  return {
    root,
    mover,
    faller,
    torso,
    neck,
    shoulders: [shoulders[0] ?? torso, shoulders[1] ?? torso],
    elbows: [elbows[0] ?? torso, elbows[1] ?? torso],
    hips: [hips[0] ?? pelvis, hips[1] ?? pelvis],
    knees: [knees[0] ?? pelvis, knees[1] ?? pelvis],
    gloves,
    sword,
    club,
    body: null,
    move: "",
    since: 0,
  };
}

function box(
  scene: Scene,
  name: string,
  parent: TransformNode,
  size: [number, number, number],
  at: [number, number, number],
  paint: StandardMaterial,
): Mesh {
  const mesh = CreateBox(
    name,
    { width: size[0], height: size[1], depth: size[2] },
    scene,
  );
  mesh.parent = parent;
  mesh.position.set(...at);
  mesh.material = paint;
  return mesh;
}

/** The floor and props of each sport, one group enabled at a time. */
function buildProps(
  scene: Scene,
  colors: FightColors,
): { props: Props; hurdles: Mesh[] } {
  const floor = material(scene, "floor", colors.floor);
  const line = material(scene, "line", colors.line);
  const red = material(scene, "rope-red", colors.red);
  const blue = material(scene, "rope-blue", colors.blue);
  const green = material(scene, "green", "#3f8f4f");
  const white = material(scene, "white", "#f2f2f2");

  const ring = node("ring", scene, null);
  box(scene, "ring-floor", ring, [3.6, 0.12, 2.4], [0, -0.06, 0], floor);
  for (const [x, z] of [
    [-1.8, -1.2],
    [1.8, -1.2],
    [-1.8, 1.2],
    [1.8, 1.2],
  ] as const) {
    box(
      scene,
      `post${x}${z}`,
      ring,
      [0.08, 1.2, 0.08],
      [x, 0.6, z],
      x < 0 ? red : blue,
    );
  }
  for (const height of [0.55, 0.85, 1.15]) {
    box(
      scene,
      `rope-back${height}`,
      ring,
      [3.6, 0.025, 0.025],
      [0, height, 1.2],
      line,
    );
    box(
      scene,
      `rope-left${height}`,
      ring,
      [0.025, 0.025, 2.4],
      [-1.8, height, 0],
      red,
    );
    box(
      scene,
      `rope-right${height}`,
      ring,
      [0.025, 0.025, 2.4],
      [1.8, height, 0],
      blue,
    );
  }

  const piste = node("piste", scene, null);
  box(scene, "piste-floor", piste, [4.4, 0.04, 0.9], [0, -0.02, 0], floor);
  box(scene, "piste-mid", piste, [0.03, 0.045, 0.9], [0, -0.01, 0], line);
  box(scene, "piste-end-red", piste, [0.05, 0.045, 0.9], [-2.2, -0.01, 0], red);
  box(
    scene,
    "piste-end-blue",
    piste,
    [0.05, 0.045, 0.9],
    [2.2, -0.01, 0],
    blue,
  );

  const track = node("track", scene, null);
  box(
    scene,
    "track-floor",
    track,
    [6, 0.04, 2],
    [0, -0.02, 0],
    material(scene, "track", "#a8553f"),
  );
  box(scene, "lane", track, [6, 0.045, 0.03], [0, -0.01, 0], white);
  const hurdles: Mesh[] = [];
  for (const lane of [-0.5, 0.5]) {
    for (let index = 0; index < 3; index += 1) {
      const hurdle = box(
        scene,
        `hurdle${lane}${index}`,
        track,
        [0.04, 0.5, 0.7],
        [index * 2 - 2, 0.25, lane],
        white,
      );
      hurdles.push(hurdle);
    }
  }

  const green_ = node("golf", scene, null);
  box(scene, "golf-floor", green_, [4.4, 0.04, 2.4], [0, -0.02, 0], green);
  const flag = CreateCylinder(
    "flag-pole",
    { height: 1.2, diameter: 0.02, tessellation: 6 },
    scene,
  );
  flag.parent = green_;
  flag.position.set(0, 0.6, 0.9);
  flag.material = white;
  box(scene, "flag", green_, [0.3, 0.18, 0.01], [0.15, 1.1, 0.9], red);
  const ball = CreateIcoSphere(
    "ball",
    { radius: 0.03, subdivisions: 1 },
    scene,
  );
  ball.parent = green_;
  ball.position.set(0, 0.03, 0);
  ball.material = white;

  return {
    props: {
      boxing: ring,
      mma: ring,
      fencing: piste,
      hurdles: track,
      golf: green_,
    },
    hurdles,
  };
}

/** Where each fighter stands in `sport`: facing each other, or racing. */
function placeFighters(fighters: Record<Side, Fighter>, sport: Sport): void {
  for (const side of SIDES) {
    const root = fighters[side].root;
    const sign = side === "red" ? -1 : 1;
    if (sport === "hurdles") {
      root.position.set(-0.6, 0, sign * 0.5);
      root.rotation.y = 0;
    } else {
      root.position.set(
        sign * (sport === "golf" ? 0.9 : sport === "fencing" ? 1.05 : 0.7),
        0,
        0,
      );
      root.rotation.y = side === "red" ? 0 : Math.PI;
    }
  }
}

function applyBody(fighter: Fighter, body: Body): void {
  fighter.mover.position.x = body.x;
  fighter.mover.position.y = body.y;
  fighter.faller.rotation.z = (body.fall * Math.PI) / 2;
  fighter.faller.position.y = 0.12 * body.fall;
  fighter.torso.rotation.z = -body.lean;
  fighter.neck.rotation.z = -body.nod;
  for (const index of [0, 1] as const) {
    const sideSign = index === 0 ? -1 : 1;
    fighter.shoulders[index].rotation.z = body.shoulder[index];
    fighter.shoulders[index].rotation.x = sideSign * body.spread[index];
    fighter.elbows[index].rotation.z = body.elbow[index];
    fighter.hips[index].rotation.z = body.hip[index];
    fighter.knees[index].rotation.z = -body.knee[index];
  }
}

function createEngine(canvas: HTMLCanvasElement): AbstractEngine {
  return new ThinEngine(canvas, true, {
    alpha: true,
    premultipliedAlpha: true,
    stencil: false,
    failIfMajorPerformanceCaveat: true,
    powerPreference: "low-power",
    loseContextOnDispose: true,
    doNotHandleTouchAction: true,
    canvasTabIndex: -1,
  });
}

/** The fight drawn on `canvas`. */
export function createFightStage(
  canvas: HTMLCanvasElement,
  options: FightStageOptions,
): FightStage {
  Logger.LogLevels = Logger.WarningLogLevel | Logger.ErrorLogLevel;
  const engine = createEngine(canvas);
  const scene = new Scene(engine);
  scene.skipPointerMovePicking = true;
  scene.skipPointerDownPicking = true;
  scene.skipPointerUpPicking = true;
  scene.detachControl();
  canvas.removeAttribute("tabindex");
  scene.skipFrustumClipping = true;
  scene.clearColor = new Color4(0, 0, 0, 0);

  const camera = new TargetCamera(
    "camera",
    new Vector3(0.2, 1.75, -4.4),
    scene,
  );
  camera.setTarget(new Vector3(0, 0.8, 0));
  camera.fov = 0.72;
  camera.minZ = 0.1;
  camera.maxZ = 40;

  const sky = new HemisphericLight("sky", new Vector3(0, 1, -0.3), scene);
  sky.intensity = 0.85;
  sky.groundColor = new Color3(0.25, 0.25, 0.3);
  const sun = new DirectionalLight("sun", new Vector3(0.4, -1, 0.6), scene);
  sun.intensity = 0.55;

  const fighters: Record<Side, Fighter> = {
    red: buildFighter(scene, "red", options.colors),
    blue: buildFighter(scene, "blue", options.colors),
  };
  const { props, hurdles } = buildProps(scene, options.colors);

  let beat = options.beat;
  let reduced = options.reducedMotion;
  let running = options.running;
  let looping = false;
  let lastFrame = 0;
  let failed = false;
  let stillRequest = 0;

  function showSport(sport: Sport): void {
    const shown = props[sport];
    for (const group of new Set(Object.values(props))) {
      group.setEnabled(group === shown);
    }
    for (const side of SIDES) {
      const fighter = fighters[side];
      for (const glove of fighter.gloves) {
        glove.setEnabled(sport === "boxing" || sport === "mma");
        glove.scaling.setAll(sport === "mma" ? 0.75 : 1);
      }
      fighter.sword.setEnabled(sport === "fencing");
      fighter.club.setEnabled(sport === "golf");
    }
    placeFighters(fighters, sport);
  }

  function draw(now: number, elapsed: number): void {
    const motion = !reduced;
    for (const side of SIDES) {
      const fighter = fighters[side];
      const move = beat.moves[side];
      if (fighter.move !== move) {
        fighter.move = move;
        fighter.since = now;
      }
      const target = bodyOf(
        beat.sport,
        move,
        now,
        fighter.since,
        OFFSET[side],
        motion,
      );
      fighter.body =
        fighter.body === null || !motion
          ? target
          : blendBody(fighter.body, target, elapsed);
      applyBody(fighter, fighter.body);
    }
    if (beat.sport === "hurdles" && motion) {
      // The hurdles come towards the runners: they run past them.
      const speed =
        beat.moves.red === "attack" || beat.moves.blue === "counter"
          ? 2.4
          : 1.8;
      for (const hurdle of hurdles) {
        hurdle.position.x -= (speed * elapsed) / 1000;
        if (hurdle.position.x < -3) {
          hurdle.position.x += 6;
        }
      }
    }
    scene.render();
  }

  function frame(): void {
    const now = performance.now();
    const elapsed = lastFrame === 0 ? 16 : Math.min(now - lastFrame, 100);
    lastFrame = now;
    try {
      draw(now, elapsed);
    } catch (error) {
      if (!failed) {
        failed = true;
        stop();
        options.onError(error);
      }
    }
  }

  function start(): void {
    if (!looping && running && !reduced && !failed) {
      looping = true;
      lastFrame = 0;
      engine.runRenderLoop(frame);
    }
  }

  function stop(): void {
    if (looping) {
      looping = false;
      engine.stopRenderLoop(frame);
    }
  }

  function drawStill(): void {
    if (stillRequest !== 0) {
      return;
    }
    stillRequest = requestAnimationFrame(() => {
      stillRequest = 0;
      lastFrame = 0;
      frame();
    });
  }

  function refresh(): void {
    if (running && !reduced) {
      start();
    } else {
      stop();
      drawStill();
    }
  }

  showSport(beat.sport);
  refresh();

  return {
    update(next) {
      if (next.sport !== beat.sport) {
        showSport(next.sport);
      }
      beat = next;
      if (!looping) {
        drawStill();
      }
    },
    setReducedMotion(next) {
      reduced = next;
      refresh();
    },
    setRunning(next) {
      running = next;
      refresh();
    },
    resize() {
      engine.resize();
      if (!looping) {
        drawStill();
      }
    },
    dispose() {
      stop();
      if (stillRequest !== 0) {
        cancelAnimationFrame(stillRequest);
      }
      scene.dispose();
      engine.dispose();
    },
  };
}
