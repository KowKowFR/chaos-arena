/**
 * The fight drawn with Babylon.js: two stylised fighters built from rounded
 * primitives (capsules and spheres: no model, no texture, nothing
 * downloaded), on the floor of the sport of the round, with its props, lit
 * by a key light, a fill light and a rim light, and grounded by soft
 * contact shadows.
 *
 * The scene only applies `bodyOf` (moves.ts) to the joints: everything that
 * decides what the fighters do is in story.ts.
 */
import {
  Color3,
  Color4,
  CreateBox,
  CreateCapsule,
  CreateCylinder,
  CreateDisc,
  CreateSphere,
  CreateTorus,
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
} from "./babylon.ts";
import { blendBody, bodyOf, type Body } from "./moves.ts";
import type { FightBeat, Sport } from "./story.ts";
import type { Defences, Side } from "../types/index.ts";

export type FightColors = Record<Side | "floor" | "line" | "skin", string>;

export type FightStageOptions = {
  beat: FightBeat;
  /** Whether WebGL runs on the graphics card; `false`: in software. */
  hardware: boolean;
  colors: FightColors;
  reducedMotion: boolean;
  running: boolean;
  /** Blue's armour: one piece per preventive defence that is on. */
  defences?: Defences;
  onError: (error: unknown) => void;
};

export type FightStage = {
  update(beat: FightBeat): void;
  setReducedMotion(reduced: boolean): void;
  setRunning(running: boolean): void;
  setDefences(defences: Defences | undefined): void;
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
const HIP_HEIGHT = THIGH + SHIN + 0.06;

type Headgear = "guard" | "mask" | "cap";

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
  hands: Mesh[];
  sword: TransformNode;
  club: TransformNode;
  headgear: Record<Headgear, TransformNode>;
  /** The armour, one piece per preventive defence. */
  armour: Record<keyof Defences, TransformNode>;
  shadow: Mesh;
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

type Finish = "matte" | "satin" | "gloss";

const SPECULAR: Record<Finish, [number, number]> = {
  matte: [0.04, 8],
  satin: [0.18, 24],
  gloss: [0.55, 64],
};

function material(
  scene: Scene,
  name: string,
  tint: Color3 | string,
  finish: Finish = "satin",
): StandardMaterial {
  const made = new StandardMaterial(name, scene);
  const diffuse = typeof tint === "string" ? color(tint) : tint;
  made.diffuseColor = diffuse;
  const [strength, power] = SPECULAR[finish];
  made.specularColor = new Color3(strength, strength, strength);
  made.specularPower = power;
  // A touch of its own colour: shadows stay coloured, never muddy.
  made.emissiveColor = diffuse.scale(0.12);
  return made;
}

/** A rounded limb hanging down from its joint. */
function limb(
  scene: Scene,
  name: string,
  parent: TransformNode,
  length: number,
  radius: number,
  paint: StandardMaterial,
): Mesh {
  const mesh = CreateCapsule(
    name,
    {
      height: length + radius * 2,
      radius,
      tessellation: 14,
      subdivisions: 1,
      capSubdivisions: 5,
    },
    scene,
  );
  mesh.parent = parent;
  mesh.position.y = -length / 2;
  mesh.material = paint;
  return mesh;
}

function ball(
  scene: Scene,
  name: string,
  parent: TransformNode,
  diameter: number,
  paint: StandardMaterial,
  segments = 16,
): Mesh {
  const mesh = CreateSphere(name, { diameter, segments }, scene);
  mesh.parent = parent;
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
  const tint = color(colors[side]);
  const shirt = material(scene, `${side}-shirt`, tint, "satin");
  const shorts = material(scene, `${side}-shorts`, tint.scale(0.55), "satin");
  const trim = material(scene, `${side}-trim`, "#f4f4f2", "satin");
  const skin = material(scene, `${side}-skin`, colors.skin, "matte");
  const glove = material(scene, `${side}-glove`, tint.scale(1.08), "gloss");
  const dark = material(scene, `${side}-dark`, "#22252b", "gloss");
  const steel = material(scene, `${side}-steel`, "#c9ced6", "gloss");

  const root = node(`${side}-root`, scene, null);
  const mover = node(`${side}-mover`, scene, root);
  const faller = node(`${side}-faller`, scene, mover);
  const pelvis = node(`${side}-pelvis`, scene, faller, HIP_HEIGHT);

  // Shorts with a white waistband.
  const hipsMesh = CreateCapsule(
    `${side}-hips`,
    { height: 0.36, radius: 0.15, tessellation: 16, capSubdivisions: 5 },
    scene,
  );
  hipsMesh.parent = pelvis;
  hipsMesh.rotation.x = Math.PI / 2;
  hipsMesh.scaling.y = 1.05;
  hipsMesh.position.y = -0.02;
  hipsMesh.material = shorts;
  const band = CreateTorus(
    `${side}-waist`,
    { diameter: 0.3, thickness: 0.05, tessellation: 24 },
    scene,
  );
  band.parent = pelvis;
  band.position.y = 0.09;
  band.scaling.z = 1.25;
  band.material = trim;

  const torso = node(`${side}-torso`, scene, pelvis, 0.08);
  const chest = CreateCapsule(
    `${side}-chest`,
    { height: 0.6, radius: 0.165, tessellation: 18, capSubdivisions: 6 },
    scene,
  );
  chest.parent = torso;
  chest.position.y = 0.28;
  chest.scaling.z = 1.3;
  chest.material = shirt;
  const neckMesh = limb(scene, `${side}-neck`, torso, 0.06, 0.05, skin);
  neckMesh.position.y = 0.57;

  const neck = node(`${side}-neckJoint`, scene, torso, 0.6);
  const head = ball(scene, `${side}-head`, neck, 0.25, skin, 20);
  head.position.y = 0.13;
  head.scaling.y = 1.08;
  // Eyes, looking at the opponent (+X): a friendly face, nobody's.
  for (const z of [-0.045, 0.045]) {
    const eye = ball(scene, `${side}-eye${z}`, head, 0.035, dark, 8);
    eye.position.set(0.112, 0.015, z);
    eye.scaling.x = 0.5;
  }
  const hair = ball(scene, `${side}-hair`, head, 0.262, dark, 16);
  hair.position.set(-0.018, 0.035, 0);
  hair.scaling.set(0.96, 0.82, 1);

  const guard = node(`${side}-guard`, scene, head);
  const pad = CreateTorus(
    `${side}-pad`,
    { diameter: 0.25, thickness: 0.06, tessellation: 24 },
    scene,
  );
  pad.parent = guard;
  pad.position.y = 0.04;
  pad.rotation.z = 0.25;
  pad.material = glove;
  const crown = ball(scene, `${side}-crown`, guard, 0.2, glove, 14);
  crown.position.set(-0.02, 0.09, 0);
  crown.scaling.y = 0.45;

  const mask = node(`${side}-mask`, scene, head);
  const mesh = ball(scene, `${side}-mesh`, mask, 0.27, dark, 16);
  mesh.position.x = 0.025;
  mesh.scaling.set(0.95, 1.05, 0.92);
  const bib = CreateCylinder(
    `${side}-bib`,
    { height: 0.06, diameter: 0.22, tessellation: 18 },
    scene,
  );
  bib.parent = mask;
  bib.position.set(0.04, -0.13, 0);
  bib.material = trim;

  const cap = node(`${side}-cap`, scene, head);
  const dome = ball(scene, `${side}-dome`, cap, 0.262, shirt, 16);
  dome.position.y = 0.05;
  dome.scaling.y = 0.6;
  const brim = CreateCylinder(
    `${side}-brim`,
    { height: 0.012, diameter: 0.18, tessellation: 18 },
    scene,
  );
  brim.parent = cap;
  brim.position.set(0.11, 0.045, 0);
  brim.scaling.z = 1.2;
  brim.material = shirt;

  const shoulders: TransformNode[] = [];
  const elbows: TransformNode[] = [];
  const gloves: Mesh[] = [];
  const hands: Mesh[] = [];
  const sword = new TransformNode(`${side}-sword`, scene);
  const club = new TransformNode(`${side}-club`, scene);
  for (const [index, z] of [
    [0, -0.2],
    [1, 0.2],
  ] as const) {
    const shoulder = node(`${side}-shoulder${index}`, scene, torso, 0.5, z);
    const cap = ball(scene, `${side}-deltoid${index}`, shoulder, 0.13, shirt);
    cap.position.y = -0.01;
    limb(scene, `${side}-upper${index}`, shoulder, UPPER_ARM, 0.052, skin);
    const elbow = node(`${side}-elbow${index}`, scene, shoulder, -UPPER_ARM);
    limb(scene, `${side}-fore${index}`, elbow, FOREARM, 0.045, skin);
    const fist = ball(scene, `${side}-glove${index}`, elbow, 0.17, glove, 18);
    fist.position.y = -FOREARM - 0.05;
    fist.scaling.set(1, 1.1, 0.95);
    gloves.push(fist);
    const cuff = CreateCylinder(
      `${side}-cuff${index}`,
      { height: 0.05, diameter: 0.12, tessellation: 16 },
      fist.getScene(),
    );
    cuff.parent = fist;
    cuff.position.y = 0.07;
    cuff.material = trim;
    const hand = ball(scene, `${side}-hand${index}`, elbow, 0.095, skin, 12);
    hand.position.y = -FOREARM - 0.03;
    hands.push(hand);
    if (index === 0) {
      sword.parent = elbow;
      sword.position.y = -FOREARM - 0.04;
      const bell = CreateCylinder(
        `${side}-bell`,
        {
          height: 0.03,
          diameterTop: 0.03,
          diameterBottom: 0.13,
          tessellation: 18,
        },
        scene,
      );
      bell.parent = sword;
      bell.position.y = -0.04;
      bell.material = steel;
      const blade = CreateCylinder(
        `${side}-blade`,
        {
          height: 0.88,
          diameterTop: 0.016,
          diameterBottom: 0.006,
          tessellation: 8,
        },
        scene,
      );
      blade.parent = sword;
      blade.position.y = -0.5;
      blade.material = steel;

      club.parent = elbow;
      club.position.y = -FOREARM - 0.04;
      const grip = CreateCylinder(
        `${side}-grip`,
        { height: 0.22, diameter: 0.032, tessellation: 10 },
        scene,
      );
      grip.parent = club;
      grip.position.y = -0.05;
      grip.material = dark;
      const shaft = CreateCylinder(
        `${side}-shaft`,
        { height: 0.68, diameter: 0.016, tessellation: 8 },
        scene,
      );
      shaft.parent = club;
      shaft.position.y = -0.49;
      shaft.material = steel;
      const clubHead = CreateCapsule(
        `${side}-clubhead`,
        { height: 0.13, radius: 0.025, tessellation: 10 },
        scene,
      );
      clubHead.parent = club;
      clubHead.rotation.z = Math.PI / 2;
      clubHead.position.set(0.05, -0.84, 0);
      clubHead.material = steel;
    }
    shoulders.push(shoulder);
    elbows.push(elbow);
  }

  const hips: TransformNode[] = [];
  const knees: TransformNode[] = [];
  for (const [index, z] of [
    [0, -0.09],
    [1, 0.09],
  ] as const) {
    const hip = node(`${side}-hip${index}`, scene, pelvis, -0.04, z);
    limb(scene, `${side}-thigh${index}`, hip, THIGH, 0.068, shorts).scaling.x =
      1.05;
    const knee = node(`${side}-knee${index}`, scene, hip, -THIGH);
    limb(scene, `${side}-shin${index}`, knee, SHIN, 0.055, skin);
    const sock = CreateCylinder(
      `${side}-sock${index}`,
      { height: 0.1, diameter: 0.115, tessellation: 16 },
      scene,
    );
    sock.parent = knee;
    sock.position.y = -SHIN + 0.04;
    sock.material = trim;
    const shoe = CreateCapsule(
      `${side}-shoe${index}`,
      { height: 0.24, radius: 0.055, tessellation: 12, capSubdivisions: 4 },
      scene,
    );
    shoe.parent = knee;
    shoe.rotation.z = Math.PI / 2;
    shoe.position.set(0.05, -SHIN - 0.04, 0);
    shoe.scaling.z = 1.15;
    shoe.material = shirt;
    hips.push(hip);
    knees.push(knee);
  }

  // A soft contact shadow: two discs, the outer one fainter.
  const shadow = CreateDisc(
    `${side}-shadow`,
    { radius: 0.36, tessellation: 32 },
    scene,
  );
  const shade = new StandardMaterial(`${side}-shade`, scene);
  shade.diffuseColor = new Color3(0, 0, 0);
  shade.specularColor = new Color3(0, 0, 0);
  shade.disableLighting = true;
  shade.alpha = 0.22;
  shadow.material = shade;
  shadow.rotation.x = Math.PI / 2;
  shadow.parent = root;
  shadow.position.y = 0.006;
  shadow.scaling.y = 0.55;
  const core = CreateDisc(
    `${side}-shadow-core`,
    { radius: 0.22, tessellation: 24 },
    scene,
  );
  core.material = shade;
  core.parent = shadow;
  core.position.z = -0.001;

  // The armour, hidden until a defence is on: a golden helmet (the config
  // guard), a breastplate (the notification queue), a shield on the front
  // arm (the spare copies).
  const gold = material(scene, `${side}-gold`, "#d8b24a", "gloss");
  const helmet = node(`${side}-helmet`, scene, head);
  const helm = ball(scene, `${side}-helm`, helmet, 0.29, gold, 18);
  helm.position.set(-0.01, 0.045, 0);
  helm.scaling.set(1, 0.72, 1);
  const crest = CreateBox(
    `${side}-crest`,
    { width: 0.2, height: 0.07, depth: 0.025 },
    scene,
  );
  crest.parent = helmet;
  crest.position.set(-0.02, 0.17, 0);
  crest.material = trim;
  const breastplate = node(`${side}-breastplate`, scene, torso);
  const plate = CreateCapsule(
    `${side}-plate`,
    { height: 0.42, radius: 0.18, tessellation: 18, capSubdivisions: 6 },
    scene,
  );
  plate.parent = breastplate;
  plate.position.y = 0.32;
  plate.scaling.set(1.02, 1, 1.32);
  plate.material = gold;
  const shield = node(`${side}-shield`, scene, elbows[0] ?? torso);
  const board = CreateCylinder(
    `${side}-board`,
    { height: 0.035, diameter: 0.42, tessellation: 28 },
    scene,
  );
  board.parent = shield;
  board.position.set(0.06, -FOREARM / 2, 0);
  board.rotation.z = Math.PI / 2;
  board.material = gold;
  const boss = ball(scene, `${side}-boss`, shield, 0.1, trim, 12);
  boss.position.set(0.085, -FOREARM / 2, 0);
  for (const piece of [helmet, breastplate, shield]) {
    for (const mesh of piece.getChildMeshes(false)) {
      mesh.setEnabled(false);
    }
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
    hands,
    sword,
    club,
    headgear: { guard, mask, cap },
    armour: {
      config_guard: helmet,
      notify_queue: breastplate,
      spare_copies: shield,
    },
    shadow,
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

function rod(
  scene: Scene,
  name: string,
  parent: TransformNode,
  length: number,
  diameter: number,
  at: [number, number, number],
  along: "x" | "z",
  paint: StandardMaterial,
): Mesh {
  const mesh = CreateCylinder(
    name,
    { height: length, diameter, tessellation: 12 },
    scene,
  );
  mesh.parent = parent;
  mesh.position.set(...at);
  if (along === "x") {
    mesh.rotation.z = Math.PI / 2;
  } else {
    mesh.rotation.x = Math.PI / 2;
  }
  mesh.material = paint;
  return mesh;
}

/** The floor and props of each sport, one group enabled at a time. */
function buildProps(
  scene: Scene,
  colors: FightColors,
): { props: Props; hurdles: TransformNode[] } {
  const red = material(scene, "red", colors.red, "satin");
  const blue = material(scene, "blue", colors.blue, "satin");
  const white = material(scene, "white", "#f2f2ef", "satin");
  const apron = material(scene, "apron", "#1d2129", "satin");
  const canvas = material(scene, "canvas", "#a9b1bd", "matte");
  const steel = material(scene, "steel", "#aeb5bf", "gloss");

  // The ring: a raised canvas on an apron, padded corner posts, three ropes.
  const ring = node("ring", scene, null);
  box(scene, "ring-apron", ring, [3.9, 0.3, 2.7], [0, -0.155, 0], apron);
  box(scene, "ring-canvas", ring, [3.8, 0.02, 2.6], [0, -0.01, 0], canvas);
  for (const x of [-1.25, 1.25]) {
    const logo = CreateDisc(
      `ring-logo${x}`,
      { radius: 0.3, tessellation: 40 },
      scene,
    );
    logo.parent = ring;
    logo.rotation.x = Math.PI / 2;
    logo.position.set(x, 0.002, 0);
    logo.material = x < 0 ? red : blue;
    logo.visibility = 0.35;
  }
  const corners = [
    [-1.85, -1.25, red],
    [1.85, -1.25, blue],
    [-1.85, 1.25, red],
    [1.85, 1.25, blue],
  ] as const;
  for (const [x, z, paint] of corners) {
    const post = CreateCylinder(
      `post${x}${z}`,
      { height: 1.3, diameter: 0.07, tessellation: 14 },
      scene,
    );
    post.parent = ring;
    post.position.set(x, 0.65, z);
    post.material = steel;
    const cushion = CreateCapsule(
      `cushion${x}${z}`,
      { height: 0.95, radius: 0.075, tessellation: 14 },
      scene,
    );
    cushion.parent = ring;
    cushion.position.set(x, 0.72, z);
    cushion.material = paint;
  }
  for (const [index, height] of [0.42, 0.72, 1.02].entries()) {
    const rope = index === 1 ? white : red;
    const other = index === 1 ? white : blue;
    rod(
      scene,
      `rope-back${height}`,
      ring,
      3.7,
      0.035,
      [0, height, 1.25],
      "x",
      white,
    );
    rod(
      scene,
      `rope-left${height}`,
      ring,
      2.5,
      0.035,
      [-1.85, height, 0],
      "z",
      rope,
    );
    rod(
      scene,
      `rope-right${height}`,
      ring,
      2.5,
      0.035,
      [1.85, height, 0],
      "z",
      other,
    );
  }

  // The fencing piste: a grey metal strip, its lines and two score lamps.
  const piste = node("piste", scene, null);
  box(scene, "piste-base", piste, [5, 0.06, 1.3], [0, -0.04, 0], apron);
  box(scene, "piste-floor", piste, [4.6, 0.03, 0.95], [0, -0.005, 0], steel);
  for (const [x, paint] of [
    [0, white],
    [-0.8, white],
    [0.8, white],
    [-2.25, red],
    [2.25, blue],
  ] as const) {
    box(scene, `piste-line${x}`, piste, [0.03, 0.034, 0.95], [x, 0, 0], paint);
  }
  for (const [x, paint] of [
    [-0.35, red],
    [0.35, blue],
  ] as const) {
    const lamp = CreateSphere(
      `lamp${x}`,
      { diameter: 0.14, segments: 14 },
      scene,
    );
    lamp.parent = piste;
    lamp.position.set(x, 1.55, 1.3);
    lamp.material = paint;
  }
  box(scene, "lamp-board", piste, [1.1, 0.26, 0.06], [0, 1.55, 1.36], apron);

  // The track: two lanes and their hurdles, which run past the racers.
  const track = node("track", scene, null);
  box(
    scene,
    "track-floor",
    track,
    [7, 0.04, 2.2],
    [0, -0.02, 0],
    material(scene, "track", "#b75b43", "matte"),
  );
  for (const z of [-1, 0, 1]) {
    box(scene, `lane${z}`, track, [7, 0.044, 0.03], [0, -0.016, z], white);
  }
  const hurdles: TransformNode[] = [];
  for (const lane of [-0.5, 0.5]) {
    for (let index = 0; index < 3; index += 1) {
      const hurdle = node(`hurdle${lane}${index}`, scene, track);
      hurdle.position.set(index * 2.2 - 2, 0, lane);
      box(
        scene,
        `hurdle-bar${lane}${index}`,
        hurdle,
        [0.05, 0.12, 0.8],
        [0, 0.5, 0],
        white,
      );
      box(
        scene,
        `hurdle-stripe${lane}${index}`,
        hurdle,
        [0.052, 0.04, 0.8],
        [0, 0.5, 0],
        lane < 0 ? red : blue,
      );
      for (const side of [-0.38, 0.38]) {
        rod(
          scene,
          `hurdle-leg${lane}${index}${side}`,
          hurdle,
          0.5,
          0.025,
          [0, 0.25, side],
          "x",
          steel,
        ).rotation.z = 0;
        box(
          scene,
          `hurdle-foot${lane}${index}${side}`,
          hurdle,
          [0.3, 0.03, 0.04],
          [-0.1, 0.015, side],
          steel,
        );
      }
      hurdles.push(hurdle);
    }
  }

  // The green: a round fairway, a lighter green, the flag and the ball.
  const golf = node("golf", scene, null);
  const fairway = CreateDisc(
    "fairway",
    { radius: 2.6, tessellation: 64 },
    scene,
  );
  fairway.parent = golf;
  fairway.rotation.x = Math.PI / 2;
  fairway.scaling.y = 0.6;
  fairway.material = material(scene, "fairway", "#3e8a4d", "matte");
  const green = CreateDisc("green", { radius: 1.1, tessellation: 48 }, scene);
  green.parent = golf;
  green.rotation.x = Math.PI / 2;
  green.position.set(0.4, 0.003, 0.9);
  green.scaling.y = 0.55;
  green.material = material(scene, "green", "#5fae63", "matte");
  const pole = CreateCylinder(
    "flag-pole",
    { height: 1.2, diameter: 0.02, tessellation: 8 },
    scene,
  );
  pole.parent = golf;
  pole.position.set(0.4, 0.6, 0.9);
  pole.material = white;
  box(scene, "flag", golf, [0.32, 0.2, 0.012], [0.56, 1.08, 0.9], red);
  const ball = CreateSphere("ball", { diameter: 0.06, segments: 12 }, scene);
  ball.parent = golf;
  ball.position.set(0, 0.03, 0);
  ball.material = white;

  return {
    props: { boxing: ring, mma: ring, fencing: piste, hurdles: track, golf },
    hurdles,
  };
}

/** Where each fighter stands in `sport`: facing each other, or racing. */
function placeFighters(fighters: Record<Side, Fighter>, sport: Sport): void {
  for (const side of SIDES) {
    const root = fighters[side].root;
    const sign = side === "red" ? -1 : 1;
    if (sport === "hurdles") {
      // Side by side in two lanes, Blue a stride ahead: a race.
      root.position.set(side === "red" ? -0.9 : -0.15, 0, sign * 0.5);
      root.rotation.y = 0;
    } else {
      const gap = sport === "golf" ? 0.9 : sport === "fencing" ? 1.05 : 0.7;
      root.position.set(sign * gap, 0, 0);
      root.rotation.y = side === "red" ? 0 : Math.PI;
    }
  }
}

function applyBody(fighter: Fighter, body: Body): void {
  fighter.mover.position.x = body.x;
  fighter.mover.position.y = body.y;
  fighter.faller.rotation.z = (body.fall * Math.PI) / 2;
  fighter.faller.position.y = 0.12 * body.fall;
  // The contact shadow follows the feet, and spreads as the body lies down.
  fighter.shadow.position.x = body.x - 0.5 * body.fall;
  fighter.shadow.scaling.x = 1 + 1.2 * body.fall;
  fighter.shadow.visibility = Math.max(0.5, 1 - body.y * 2);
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

function engineOn(
  canvas: HTMLCanvasElement,
  hardwareOnly: boolean,
): AbstractEngine {
  return new ThinEngine(canvas, true, {
    alpha: true,
    premultipliedAlpha: true,
    stencil: false,
    failIfMajorPerformanceCaveat: hardwareOnly,
    powerPreference: "default",
    loseContextOnDispose: true,
    doNotHandleTouchAction: true,
    canvasTabIndex: -1,
  });
}

/**
 * The engine on the graphics card when there is one, else in software:
 * the probe can say "hardware" and the context still be refused (another
 * tab took the last one, the driver changed its mind).
 */
export function createEngine(
  canvas: HTMLCanvasElement,
  hardware: boolean,
  make: typeof engineOn = engineOn,
): AbstractEngine {
  if (hardware) {
    try {
      return make(canvas, true);
    } catch (error) {
      console.info(
        "[fight] No WebGL context on the graphics card: drawing in software.",
        error,
      );
    }
  }
  return make(canvas, false);
}

/** The fight drawn on `canvas`. */
export function createFightStage(
  canvas: HTMLCanvasElement,
  options: FightStageOptions,
): FightStage {
  Logger.LogLevels = Logger.WarningLogLevel | Logger.ErrorLogLevel;
  const engine = createEngine(canvas, options.hardware);
  const scene = new Scene(engine);
  scene.skipPointerMovePicking = true;
  scene.skipPointerDownPicking = true;
  scene.skipPointerUpPicking = true;
  scene.detachControl();
  canvas.removeAttribute("tabindex");
  scene.skipFrustumClipping = true;
  scene.clearColor = new Color4(0, 0, 0, 0);

  // Sharp on high-density screens, without paying for more than 2x. In
  // software, one pixel per CSS pixel: the processor draws every one.
  engine.setHardwareScalingLevel(
    options.hardware ? 1 / Math.min(2, window.devicePixelRatio || 1) : 1,
  );

  const EYE = new Vector3(0.3, 1.55, -3.95);
  const LOOK = new Vector3(0, 0.88, 0);
  const camera = new TargetCamera("camera", EYE.clone(), scene);
  camera.setTarget(LOOK);
  camera.fov = 0.7;
  camera.minZ = 0.1;
  camera.maxZ = 40;

  // Three-point lighting: a soft fill from the sky, a warm key light from
  // the front left, a cool rim light from behind that outlines the bodies.
  const fill = new HemisphericLight("fill", new Vector3(0, 1, -0.2), scene);
  fill.intensity = 0.62;
  fill.diffuse = new Color3(0.93, 0.95, 1);
  fill.groundColor = new Color3(0.2, 0.19, 0.24);
  fill.specular = new Color3(0, 0, 0);
  const key = new DirectionalLight(
    "key",
    new Vector3(0.45, -0.85, 0.55),
    scene,
  );
  key.intensity = 0.95;
  key.diffuse = new Color3(1, 0.95, 0.88);
  const rim = new DirectionalLight("rim", new Vector3(-0.2, -0.35, -1), scene);
  rim.intensity = 0.7;
  rim.diffuse = new Color3(0.75, 0.85, 1);
  rim.specular = new Color3(0.6, 0.7, 1);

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

  /** Blue wears one piece of armour per defence that is on. */
  function showArmour(defences: Defences | undefined): void {
    const armour = fighters.blue.armour;
    for (const key of Object.keys(armour) as (keyof Defences)[]) {
      for (const mesh of armour[key].getChildMeshes(false)) {
        mesh.setEnabled(defences?.[key] === true);
      }
    }
  }

  function showSport(sport: Sport): void {
    const shown = props[sport];
    for (const group of new Set(Object.values(props))) {
      group.setEnabled(group === shown);
    }
    for (const side of SIDES) {
      const fighter = fighters[side];
      const gloved = sport === "boxing" || sport === "mma";
      for (const glove of fighter.gloves) {
        glove.setEnabled(gloved);
        glove.scaling.set(
          sport === "mma" ? 0.7 : 1,
          sport === "mma" ? 0.75 : 1.1,
          sport === "mma" ? 0.7 : 0.95,
        );
      }
      for (const hand of fighter.hands) {
        hand.setEnabled(!gloved);
      }
      // The meshes are switched, not their group: a group switched back on
      // under a moving mesh can keep a stale position.
      const show = (group: TransformNode, on: boolean) => {
        for (const mesh of group.getChildMeshes(false)) {
          mesh.setEnabled(on);
        }
      };
      show(fighter.headgear.guard, sport === "boxing");
      show(fighter.headgear.mask, sport === "fencing");
      show(fighter.headgear.cap, sport === "golf" || sport === "hurdles");
      show(fighter.sword, sport === "fencing");
      show(fighter.club, sport === "golf");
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
    if (motion) {
      // The camera drifts a little around the fight: the scene breathes.
      const drift = now / 1000;
      camera.position.set(
        EYE.x + 0.45 * Math.sin(drift * 0.17),
        EYE.y + 0.06 * Math.sin(drift * 0.23),
        EYE.z + 0.15 * Math.cos(drift * 0.17),
      );
      camera.setTarget(LOOK);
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
          hurdle.position.x += 6.6;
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
  showArmour(options.defences);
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
    setDefences(next) {
      showArmour(next);
      if (!looping) {
        drawStill();
      }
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
