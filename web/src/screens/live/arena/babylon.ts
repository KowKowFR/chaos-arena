/**
 * Every part of Babylon.js the arena uses, imported here and nowhere else.
 *
 * Deep imports only, never the `@babylonjs/core` index: the build keeps just
 * these modules and what they import, in the chunk of the scene, which only
 * the Live screen loads (ArenaCard.tsx).
 *
 * The engine is `ThinEngine`, not `Engine`: the arena needs no texture
 * loader, render target, loading screen, audio or pointer lock, which
 * `Engine` brings along. Babylon adds the engine features it needs as side
 * effects of the imports below; each one names what needs it. Nothing here
 * downloads anything: no loader, no environment, no font, no decoder.
 */
export { ThinEngine } from "@babylonjs/core/Engines/thinEngine";
export type { AbstractEngine } from "@babylonjs/core/Engines/abstractEngine";
export { Scene } from "@babylonjs/core/scene";
export { TargetCamera } from "@babylonjs/core/Cameras/targetCamera";
export { HemisphericLight } from "@babylonjs/core/Lights/hemisphericLight";
export { DirectionalLight } from "@babylonjs/core/Lights/directionalLight";
export { StandardMaterial } from "@babylonjs/core/Materials/standardMaterial";
export { Color3, Color4 } from "@babylonjs/core/Maths/math.color";
export { Matrix, Quaternion, Vector3 } from "@babylonjs/core/Maths/math.vector";
export { Mesh } from "@babylonjs/core/Meshes/mesh";
export { TransformNode } from "@babylonjs/core/Meshes/transformNode";
export { VertexData } from "@babylonjs/core/Meshes/mesh.vertexData";
export { VertexBuffer } from "@babylonjs/core/Buffers/buffer";
export { CreateBox } from "@babylonjs/core/Meshes/Builders/boxBuilder";
export { CreateCylinder } from "@babylonjs/core/Meshes/Builders/cylinderBuilder";
export { CreateIcoSphere } from "@babylonjs/core/Meshes/Builders/icoSphereBuilder";
export { CreateTorus } from "@babylonjs/core/Meshes/Builders/torusBuilder";
export { Logger } from "@babylonjs/core/Misc/logger";

// Side effects.
// Thin instances (rack lights, servers, keys, lines of code, ring dashes):
// adds `thinInstanceSetBuffer` and its kin to `Mesh`.
import "@babylonjs/core/Meshes/thinInstanceMesh";
// Uniform buffers, which every material and the scene bind each frame.
import "@babylonjs/core/Engines/Extensions/engine.uniformBuffer";
// Blending of the transparent meshes: glows, soft shadows, the attack wave.
import "@babylonjs/core/Engines/Extensions/engine.alpha";
import "@babylonjs/core/Engines/AbstractEngine/abstractEngine.alpha";
// Updates of the thin instance buffers (colors of the lights and keys).
import "@babylonjs/core/Engines/Extensions/engine.dynamicBuffer";
// Depth, stencil and render-pass state the scene sets while it renders.
import "@babylonjs/core/Engines/AbstractEngine/abstractEngine.states";
import "@babylonjs/core/Engines/AbstractEngine/abstractEngine.stencil";
import "@babylonjs/core/Engines/AbstractEngine/abstractEngine.renderPass";
// The input element of the canvas, which the scene asks for when it is
// created (the arena then detaches every input: nothing is picked).
import "@babylonjs/core/Engines/AbstractEngine/abstractEngine.dom";
