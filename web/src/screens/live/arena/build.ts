/**
 * The meshes of the arena, built from primitives: a round platform inside a
 * dashed ring (the ring of the logo mark), the server rack in the middle,
 * and a desk on each side where a hooded hacker sits at a keyboard and a
 * monitor. No model, texture or font is loaded.
 *
 * World units are metres. X runs from Red (left) to Blue (right), Y is up,
 * and the camera looks along +Z from the front. Each station is built in
 * its own frame, the hacker facing +X, then turned to face the rack and a
 * little towards the camera, so that the screens and the hands show.
 *
 * Draw calls are few: furniture that never moves is merged per material,
 * and repeated parts (keys, lines of code, servers, lights, ring dashes)
 * are thin instances of one cube.
 */
import type { Side } from "../../../types/index.ts";
import {
  Color3,
  CreateBox,
  CreateCylinder,
  CreateIcoSphere,
  CreateTorus,
  DirectionalLight,
  HemisphericLight,
  Matrix,
  Mesh,
  Quaternion,
  StandardMaterial,
  TransformNode,
  Vector3,
  VertexData,
  type Scene,
} from "./babylon.ts";
import type { Rgb } from "./color.ts";
import type { Point } from "./framing.ts";
import type { SceneColors } from "./palette.ts";

/** Materials whose color comes from one role of `SceneColors`. */
const LIT_ROLES = [
  "floor",
  "ring",
  "desk",
  "deskLegs",
  "chair",
  "device",
  "rack",
  "rackUnit",
  "trousers",
  "face",
  "hands",
] as const;

type LitRole = (typeof LIT_ROLES)[number];

/** A unit cube drawn many times, where each copy is and its color. */
export type Instances = {
  mesh: Mesh;
  /** A matrix per copy: change it, then `mesh.thinInstanceBufferUpdated("matrix")`. */
  matrices: Float32Array;
  /** RGBA per copy: change it, then `mesh.thinInstanceBufferUpdated("color")`. */
  colors: Float32Array;
};

/** The moving parts of one hacker and the devices it lights up. */
export type HackerRig = {
  /** At the hip: leans and lifts the whole upper body. */
  torso: TransformNode;
  /** At the base of the head. */
  neck: TransformNode;
  /** At each shoulder, the hacker's +Z side first. */
  shoulders: [TransformNode, TransformNode];
  /** At each elbow, in the same order. */
  elbows: [TransformNode, TransformNode];
  /** Key caps. */
  keys: Instances;
  /** Lines of code on the screen. */
  lines: Instances;
};

export type ArenaWorld = {
  hackers: Record<Side, HackerRig>;
  /** The rack's lights: `leds`, then one bar per server, then two strips. */
  lights: Instances;
  lightLayout: { leds: number; bars: number; strips: number };
  /** The beacon on top of the rack. */
  beacon: StandardMaterial;
  /** The glow of the rack: a pool of light on the floor, a halo behind. */
  glow: StandardMaterial;
  /** The ring that runs over the floor when the attack lands. */
  wave: Mesh;
  waveMaterial: StandardMaterial;
  /** The dashed ring, which turns slowly while a round is played. */
  ring: TransformNode;
  hemi: HemisphericLight;
  sun: DirectionalLight;
  /** Colors the materials that do not change from frame to frame. */
  recolor(colors: SceneColors): void;
  /** Materials that only change with the palette: frozen in between. */
  frozen: StandardMaterial[];
  /** Meshes that never move. */
  still: Mesh[];
  /** Points that must stay in view, whatever the size of the canvas. */
  framed: Point[];
};

/** Key caps on a keyboard: three rows of ten. */
const KEY_ROWS = 3;
const KEY_COLUMNS = 10;
export const KEY_COUNT = KEY_ROWS * KEY_COLUMNS;

/** Lines of code on a screen. */
export const LINE_COUNT = 8;

/** Radius of the dashed ring around the platform. */
const RING_RADIUS = 3.22;

/** Servers in the rack, and lights per server. */
const UNITS = 7;
const LEDS_PER_UNIT = 6;

/** Where each station stands, and how far it turns towards the camera. */
const STATION_X = 1.95;
const STATION_TURN = 0.32;

/** Share of a lit color that shows even in shade: flat, low-poly shading. */
const SELF_LIGHT = 0.42;

const color3 = ({ r, g, b }: Rgb) => new Color3(r, g, b);

function litMaterial(name: string, scene: Scene): StandardMaterial {
  const material = new StandardMaterial(name, scene);
  material.specularColor = Color3.Black();
  return material;
}

function paintLit(material: StandardMaterial, color: Rgb): void {
  material.diffuseColor = color3(color);
  material.emissiveColor = color3(color).scale(SELF_LIGHT);
}

/** A material that shows its color as is, whatever the light. */
function unlitMaterial(name: string, scene: Scene): StandardMaterial {
  const material = new StandardMaterial(name, scene);
  material.disableLighting = true;
  material.diffuseColor = Color3.Black();
  material.specularColor = Color3.Black();
  material.emissiveColor = Color3.White();
  return material;
}

type Place = {
  position?: [number, number, number];
  rotation?: [number, number, number];
  scaling?: [number, number, number];
  parent?: TransformNode;
};

function place<T extends TransformNode>(node: T, where: Place): T {
  if (where.parent) {
    node.parent = where.parent;
  }
  if (where.position) {
    node.position.set(...where.position);
  }
  if (where.rotation) {
    node.rotation.set(...where.rotation);
  }
  if (where.scaling) {
    node.scaling.set(...where.scaling);
  }
  return node;
}

function pivot(name: string, scene: Scene, where: Place): TransformNode {
  return place(new TransformNode(name, scene), where);
}

function box(
  name: string,
  size: [number, number, number],
  scene: Scene,
  where: Place,
): Mesh {
  const [width, height, depth] = size;
  return place(CreateBox(name, { width, height, depth }, scene), where);
}

/** A faceted prism (a cylinder with few sides), flat shaded. */
function prism(
  name: string,
  shape: { height: number; top: number; bottom: number; sides: number },
  scene: Scene,
  where: Place,
): Mesh {
  const mesh = CreateCylinder(
    name,
    {
      height: shape.height,
      diameterTop: shape.top,
      diameterBottom: shape.bottom,
      tessellation: shape.sides,
    },
    scene,
  );
  mesh.convertToFlatShadedMesh();
  return place(mesh, where);
}

/** A faceted ball. */
function gem(name: string, radius: number, scene: Scene, where: Place): Mesh {
  return place(
    CreateIcoSphere(name, { radius, subdivisions: 2, flat: true }, scene),
    where,
  );
}

/**
 * `parts` merged into one mesh painted with `material`, in the frame of
 * `parent`: one draw call for furniture that never moves.
 */
function merge(
  name: string,
  parts: Mesh[],
  material: StandardMaterial,
  parent: TransformNode | null,
): Mesh {
  const merged = Mesh.MergeMeshes(parts, true, true);
  if (merged === null) {
    throw new Error(`Could not merge ${name}`);
  }
  merged.name = name;
  merged.material = material;
  merged.parent = parent;
  return merged;
}

/**
 * A flat disc, lying on the floor unless turned, whose opacity fades from
 * its centre to its rim as `falloff` says (0: centre, 1: rim): a soft
 * shadow, a pool of light or a halo, without a texture.
 */
function radialDisc(
  name: string,
  radius: number,
  scene: Scene,
  where: Place,
  falloff: (distance: number) => number,
): Mesh {
  const rings = 6;
  const segments = 40;
  const positions: number[] = [0, 0, 0];
  const normals: number[] = [0, 1, 0];
  const colors: number[] = [1, 1, 1, falloff(0)];
  const indices: number[] = [];
  for (let ring = 1; ring <= rings; ring += 1) {
    const distance = ring / rings;
    for (let step = 0; step < segments; step += 1) {
      const angle = (step / segments) * Math.PI * 2;
      positions.push(
        Math.cos(angle) * distance * radius,
        0,
        Math.sin(angle) * distance * radius,
      );
      normals.push(0, 1, 0);
      colors.push(1, 1, 1, falloff(distance));
    }
  }
  const vertex = (ring: number, step: number) =>
    ring === 0 ? 0 : 1 + (ring - 1) * segments + (step % segments);
  for (let ring = 0; ring < rings; ring += 1) {
    for (let step = 0; step < segments; step += 1) {
      if (ring === 0) {
        indices.push(0, vertex(1, step + 1), vertex(1, step));
      } else {
        const a = vertex(ring, step);
        const b = vertex(ring, step + 1);
        const c = vertex(ring + 1, step);
        const d = vertex(ring + 1, step + 1);
        indices.push(a, b, c, b, d, c);
      }
    }
  }
  const mesh = new Mesh(name, scene);
  const data = new VertexData();
  data.positions = positions;
  data.normals = normals;
  data.indices = indices;
  data.colors = colors;
  data.applyToMesh(mesh);
  mesh.hasVertexAlpha = true;
  return place(mesh, where);
}

/** Writes the matrix of copy `index` into `buffer`. */
function writeMatrix(
  buffer: Float32Array,
  index: number,
  size: [number, number, number],
  position: [number, number, number],
  yaw = 0,
): void {
  Matrix.Compose(
    new Vector3(...size),
    Quaternion.RotationYawPitchRoll(yaw, 0, 0),
    new Vector3(...position),
  ).copyToArray(buffer, index * 16);
}

/**
 * A unit cube drawn `count` times, each copy placed by `layout`: thin
 * instances, one draw call for all of them. A `colored` copy has its own
 * color, white until written; a `movable` one can be placed again.
 */
function instanced(
  name: string,
  count: number,
  scene: Scene,
  material: StandardMaterial,
  parent: TransformNode | null,
  { colored = false, movable = false },
  layout: (buffer: Float32Array) => void,
): Instances {
  const mesh = CreateBox(name, { size: 1 }, scene);
  mesh.material = material;
  mesh.parent = parent;
  const matrices = new Float32Array(count * 16);
  layout(matrices);
  mesh.thinInstanceSetBuffer("matrix", matrices, 16, !movable);
  const colors = new Float32Array(count * 4).fill(1);
  if (colored) {
    mesh.thinInstanceSetBuffer("color", colors, 4, false);
  }
  return { mesh, matrices, colors };
}

/** Writes `color` at `index` of a color buffer of `Instances`. */
export function writeColor(
  buffer: Float32Array,
  index: number,
  color: Rgb,
): void {
  buffer[index * 4] = color.r;
  buffer[index * 4 + 1] = color.g;
  buffer[index * 4 + 2] = color.b;
  buffer[index * 4 + 3] = 1;
}

/**
 * Places line `line` of a screen, counted from the top, `length` long (from
 * 0 to 1 of the width it may take), left-aligned.
 */
export function writeLine(
  buffer: Float32Array,
  line: number,
  length: number,
): void {
  const width = 0.56 * Math.min(1, Math.max(0, length));
  writeMatrix(
    buffer,
    line,
    [0.004, 0.016, Math.max(width, 0.001)],
    [-0.002, 0.54 - line * 0.04, -0.29 + width / 2],
  );
}

type Materials = Record<LitRole, StandardMaterial> & {
  hoodie: Record<Side, StandardMaterial>;
  screen: Record<Side, StandardMaterial>;
  keys: StandardMaterial;
  unlit: StandardMaterial;
  shadow: StandardMaterial;
};

function createMaterials(scene: Scene): Materials {
  const lit = {} as Record<LitRole, StandardMaterial>;
  for (const role of LIT_ROLES) {
    lit[role] = litMaterial(role, scene);
  }
  // Keys take their color from their copies: white under the light.
  const keys = litMaterial("keys", scene);
  keys.diffuseColor = Color3.White();
  keys.emissiveColor = new Color3(SELF_LIGHT, SELF_LIGHT, SELF_LIGHT);
  // Flat discs seen from above or from the front: both faces drawn.
  const shadow = unlitMaterial("shadow", scene);
  shadow.backFaceCulling = false;
  shadow.zOffset = -2;
  return {
    ...lit,
    hoodie: {
      red: litMaterial("hoodie-red", scene),
      blue: litMaterial("hoodie-blue", scene),
    },
    screen: {
      red: unlitMaterial("screen-red", scene),
      blue: unlitMaterial("screen-blue", scene),
    },
    keys,
    unlit: unlitMaterial("lights", scene),
    shadow,
  };
}

/** The station of `side`: chair, desk, keyboard, monitor and hacker. */
function buildStation(
  side: Side,
  scene: Scene,
  materials: Materials,
  still: Mesh[],
  framed: Mesh[],
): HackerRig {
  // The local Z that points to the camera: the two stations mirror each other.
  const front = side === "red" ? -1 : 1;
  const root = pivot(`station-${side}`, scene, {
    position: [side === "red" ? -STATION_X : STATION_X, 0, 0.15],
    rotation: [0, side === "red" ? STATION_TURN : Math.PI - STATION_TURN, 0],
  });

  const chair = merge(
    `chair-${side}`,
    [
      box("seat", [0.46, 0.07, 0.46], scene, { position: [-0.06, 0.42, 0] }),
      box("back", [0.06, 0.52, 0.42], scene, {
        position: [-0.3, 0.72, 0],
        rotation: [0, 0, 0.14],
      }),
      prism(
        "pole",
        { height: 0.36, top: 0.05, bottom: 0.05, sides: 6 },
        scene,
        {
          position: [-0.06, 0.21, 0],
        },
      ),
      prism("base", { height: 0.04, top: 0.5, bottom: 0.54, sides: 5 }, scene, {
        position: [-0.06, 0.03, 0],
      }),
    ],
    materials.chair,
    root,
  );
  const desk = merge(
    `desk-${side}`,
    [box("top", [0.64, 0.045, 1.22], scene, { position: [0.66, 0.745, 0] })],
    materials.desk,
    root,
  );
  const deskLegs = merge(
    `desk-legs-${side}`,
    [0.4, 0.92].flatMap((x) =>
      [0.55, -0.55].map((z) =>
        box("leg", [0.04, 0.725, 0.04], scene, { position: [x, 0.3625, z] }),
      ),
    ),
    materials.deskLegs,
    root,
  );
  framed.push(chair, desk, deskLegs);
  still.push(
    chair,
    desk,
    deskLegs,
    merge(
      `legs-${side}`,
      [0.1, -0.1].flatMap((z) => [
        box("thigh", [0.44, 0.14, 0.14], scene, { position: [0.16, 0.53, z] }),
        box("shin", [0.12, 0.46, 0.12], scene, { position: [0.36, 0.26, z] }),
      ]),
      materials.trousers,
      root,
    ),
    merge(
      `devices-${side}`,
      [
        box("keyboard", [0.17, 0.022, 0.46], scene, {
          position: [0.47, 0.778, 0],
        }),
        ...[0.1, -0.1].map((z) =>
          box("shoe", [0.22, 0.07, 0.11], scene, {
            position: [0.41, 0.035, z],
          }),
        ),
      ],
      materials.device,
      root,
    ),
  );

  const keys = instanced(
    `keys-${side}`,
    KEY_COUNT,
    scene,
    materials.keys,
    root,
    { colored: true },
    (buffer) => {
      for (let row = 0; row < KEY_ROWS; row += 1) {
        for (let column = 0; column < KEY_COLUMNS; column += 1) {
          writeMatrix(
            buffer,
            row * KEY_COLUMNS + column,
            [0.034, 0.012, 0.033],
            [
              0.47 + (row - 1) * 0.045,
              0.795,
              (column - (KEY_COLUMNS - 1) / 2) * 0.041,
            ],
          );
        }
      }
    },
  );
  still.push(keys.mesh);

  // The monitor at the back of the desk, its screen turned to the hacker
  // and a little to the camera.
  const monitor = pivot(`monitor-${side}`, scene, {
    parent: root,
    position: [0.86, 0.7675, -0.1 * front],
    rotation: [0, 0.8 * front, 0],
  });
  still.push(
    merge(
      `monitor-body-${side}`,
      [
        box("foot", [0.16, 0.015, 0.22], scene, {
          position: [0.03, 0.0075, 0],
        }),
        box("neck", [0.03, 0.2, 0.05], scene, { position: [0.05, 0.1, 0] }),
        box("body", [0.035, 0.42, 0.72], scene, { position: [0.025, 0.39, 0] }),
      ],
      materials.device,
      monitor,
    ),
  );
  const glass = box(`screen-${side}`, [0.006, 0.37, 0.66], scene, {
    parent: monitor,
    position: [0.004, 0.39, 0],
  });
  glass.material = materials.screen[side];
  still.push(glass);
  const lines = instanced(
    `lines-${side}`,
    LINE_COUNT,
    scene,
    materials.unlit,
    monitor,
    { colored: true, movable: true },
    (buffer) => {
      for (let line = 0; line < LINE_COUNT; line += 1) {
        writeLine(buffer, line, 0.2 + ((line * 37) % 60) / 100);
      }
    },
  );
  still.push(lines.mesh);

  // The hacker: the legs are still, the upper body moves.
  const hoodie = materials.hoodie[side];
  const torso = pivot(`torso-${side}`, scene, {
    parent: root,
    position: [0, 0.56, 0],
  });
  prism(
    `body-${side}`,
    { height: 0.56, top: 0.4, bottom: 0.33, sides: 6 },
    scene,
    {
      parent: torso,
      position: [-0.01, 0.28, 0],
      scaling: [0.62, 1, 1],
    },
  ).material = hoodie;
  const neck = pivot(`neck-${side}`, scene, {
    parent: torso,
    position: [0.02, 0.56, 0],
  });
  // The face, dark, peeks out of the hood.
  gem(`face-${side}`, 0.105, scene, {
    parent: neck,
    position: [0.05, 0.135, 0],
  }).material = materials.face;
  gem(`hood-${side}`, 0.15, scene, {
    parent: neck,
    position: [-0.03, 0.155, 0],
  }).material = hoodie;

  const arm = (index: 0 | 1, z: number) => {
    const shoulder = pivot(`shoulder-${side}-${index}`, scene, {
      parent: torso,
      position: [0, 0.5, z],
    });
    prism(
      `upper-arm-${side}-${index}`,
      { height: 0.28, top: 0.09, bottom: 0.08, sides: 6 },
      scene,
      {
        parent: shoulder,
        position: [0, -0.14, 0],
      },
    ).material = hoodie;
    const elbow = pivot(`elbow-${side}-${index}`, scene, {
      parent: shoulder,
      position: [0, -0.28, 0],
    });
    prism(
      `forearm-${side}-${index}`,
      { height: 0.25, top: 0.08, bottom: 0.07, sides: 6 },
      scene,
      {
        parent: elbow,
        position: [0, -0.125, 0],
      },
    ).material = hoodie;
    box(`hand-${side}-${index}`, [0.08, 0.05, 0.065], scene, {
      parent: elbow,
      position: [0, -0.28, 0],
    }).material = materials.hands;
    return { shoulder, elbow };
  };
  const first = arm(0, 0.205);
  const second = arm(1, -0.205);

  return {
    torso,
    neck,
    shoulders: [first.shoulder, second.shoulder],
    elbows: [first.elbow, second.elbow],
    keys,
    lines,
  };
}

/** Builds the whole arena in `scene`, painted with `colors`. */
export function buildArena(scene: Scene, colors: SceneColors): ArenaWorld {
  const materials = createMaterials(scene);
  const still: Mesh[] = [];
  const framed: Mesh[] = [];

  const hemi = new HemisphericLight("sky", new Vector3(0.25, 1, -0.4), scene);
  hemi.specular = Color3.Black();
  const sun = new DirectionalLight("sun", new Vector3(0.5, -0.85, 0.6), scene);
  sun.specular = Color3.Black();

  // The platform and the dashed ring around it.
  const platform = prism(
    "platform",
    { height: 0.12, top: 5.9, bottom: 6.0, sides: 72 },
    scene,
    {
      position: [0, -0.06, 0.1],
    },
  );
  platform.material = materials.floor;
  still.push(platform);
  const ring = pivot("ring", scene, { position: [0, -0.03, 0.1] });
  const dashes = 40;
  instanced(
    "ring-dashes",
    dashes,
    scene,
    materials.ring,
    ring,
    {},
    (buffer) => {
      for (let dash = 0; dash < dashes; dash += 1) {
        const angle = (dash / dashes) * Math.PI * 2;
        writeMatrix(
          buffer,
          dash,
          [0.035, 0.03, 0.26],
          [Math.cos(angle) * RING_RADIUS, 0, Math.sin(angle) * RING_RADIUS],
          -angle,
        );
      }
    },
  );

  // Soft shadows under the stations and the rack.
  const shade = (name: string, radius: number, x: number, z: number) => {
    const disc = radialDisc(
      name,
      radius,
      scene,
      { position: [x, 0.004, z] },
      (d) => (d >= 1 ? 0 : 0.5 * (1 - d * d) ** 2),
    );
    disc.material = materials.shadow;
    still.push(disc);
  };
  shade("shadow-red", 0.95, -STATION_X + 0.3, 0.1);
  shade("shadow-blue", 0.95, STATION_X - 0.3, 0.1);
  shade("shadow-rack", 0.8, 0, 0.25);

  // The pool of light around the rack, in the leader's color.
  const glow = unlitMaterial("glow", scene);
  glow.backFaceCulling = false;
  glow.zOffset = -4;
  const pool = radialDisc(
    "glow",
    1.55,
    scene,
    { position: [0, 0.006, 0.1] },
    (d) => (d >= 1 ? 0 : (1 - d) ** 1.6),
  );
  pool.material = glow;
  // And a halo behind it, facing the camera: the glow of the lights,
  // without a post-process.
  const halo = radialDisc(
    "halo",
    1,
    scene,
    {
      position: [0, 0.9, 0.72],
      rotation: [-Math.PI / 2, 0, 0],
      scaling: [1.3, 1, 1.0],
    },
    (d) => (d >= 1 ? 0 : 0.9 * (1 - d) ** 1.3),
  );
  halo.material = glow;
  still.push(pool, halo);

  // The rack, its servers and its lights.
  const rack = pivot("rack", scene, { position: [0, 0, 0.25] });
  const cabinet = merge(
    "rack-body",
    [
      box("cabinet", [0.88, 1.72, 0.7], scene, { position: [0, 0.9, 0] }),
      box("plinth", [0.94, 0.07, 0.76], scene, { position: [0, 0.035, 0] }),
    ],
    materials.rack,
    rack,
  );
  framed.push(cabinet);
  still.push(
    cabinet,
    merge(
      "rack-top",
      [box("cap", [0.94, 0.05, 0.76], scene, { position: [0, 1.785, 0] })],
      materials.rackUnit,
      rack,
    ),
  );
  const face = -0.35;
  const unitY = (unit: number) => 0.34 + unit * 0.2;
  const servers = instanced(
    "servers",
    UNITS,
    scene,
    materials.rackUnit,
    rack,
    {},
    (buffer) => {
      for (let unit = 0; unit < UNITS; unit += 1) {
        writeMatrix(
          buffer,
          unit,
          [0.8, 0.17, 0.03],
          [0, unitY(unit), face - 0.012],
        );
      }
    },
  );
  still.push(servers.mesh);

  const leds = UNITS * LEDS_PER_UNIT;
  const bars = UNITS;
  const strips = 2;
  const lights = instanced(
    "rack-lights",
    leds + bars + strips,
    scene,
    materials.unlit,
    rack,
    { colored: true },
    (buffer) => {
      for (let unit = 0; unit < UNITS; unit += 1) {
        for (let led = 0; led < LEDS_PER_UNIT; led += 1) {
          writeMatrix(
            buffer,
            unit * LEDS_PER_UNIT + led,
            [0.044, 0.03, 0.012],
            [0.07 + led * 0.058, unitY(unit), face - 0.032],
          );
        }
        writeMatrix(
          buffer,
          leds + unit,
          [0.24, 0.022, 0.012],
          [-0.19, unitY(unit), face - 0.032],
        );
      }
      for (const [index, x] of [-0.425, 0.425].entries()) {
        writeMatrix(
          buffer,
          leds + bars + index,
          [0.04, 1.6, 0.014],
          [x, 0.92, face - 0.004],
        );
      }
    },
  );
  still.push(lights.mesh);

  const beacon = unlitMaterial("beacon", scene);
  const lamp = prism(
    "beacon",
    { height: 0.09, top: 0.12, bottom: 0.16, sides: 8 },
    scene,
    {
      parent: rack,
      position: [0, 1.855, 0],
    },
  );
  lamp.material = beacon;
  still.push(lamp);

  // The wave of the attack, invisible until it lands.
  const waveMaterial = unlitMaterial("wave", scene);
  waveMaterial.alpha = 0;
  const wave = CreateTorus(
    "wave",
    { diameter: 1, thickness: 0.035, tessellation: 64 },
    scene,
  );
  wave.position.set(0, 0.03, 0.25);
  wave.material = waveMaterial;

  const hackers = {
    red: buildStation("red", scene, materials, still, framed),
    blue: buildStation("blue", scene, materials, still, framed),
  };

  const recolor = (palette: SceneColors) => {
    for (const role of LIT_ROLES) {
      paintLit(materials[role], palette[role]);
    }
    for (const side of ["red", "blue"] as const) {
      paintLit(materials.hoodie[side], palette.side[side]);
      // Dark glass, tinted by the side.
      materials.screen[side].emissiveColor = Color3.Lerp(
        color3(palette.screen),
        color3(palette.side[side]),
        0.14,
      );
    }
    materials.shadow.emissiveColor = color3(palette.shadow);
    hemi.diffuse = color3(palette.sky);
    hemi.groundColor = color3(palette.ground);
  };
  recolor(colors);

  return {
    hackers,
    lights,
    lightLayout: { leds, bars, strips },
    beacon,
    glow,
    wave,
    waveMaterial,
    ring,
    hemi,
    sun,
    recolor,
    frozen: [
      ...LIT_ROLES.map((role) => materials[role]),
      materials.hoodie.red,
      materials.hoodie.blue,
      materials.screen.red,
      materials.screen.blue,
      materials.keys,
      materials.unlit,
      materials.shadow,
    ],
    still,
    framed: framePoints(framed),
  };
}

/**
 * What must stay in view: the corners of the furniture and the rack, the
 * beacon, the raised hands of a cheering hacker, and the sides of the ring.
 * The front of the platform may run off the bottom of the canvas.
 */
function framePoints(meshes: Mesh[]): Point[] {
  const points: Point[] = [];
  for (const mesh of meshes) {
    mesh.computeWorldMatrix(true);
    for (const corner of mesh.getBoundingInfo().boundingBox.vectorsWorld) {
      points.push([corner.x, corner.y, corner.z]);
    }
  }
  points.push(
    [0, 1.92, 0.25],
    [-STATION_X, 1.8, 0.15],
    [STATION_X, 1.8, 0.15],
    [-RING_RADIUS, -0.03, 0.1],
    [RING_RADIUS, -0.03, 0.1],
  );
  return points;
}
