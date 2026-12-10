// The Babylon.js pieces the fight uses: those of the arena (deep imports
// only, so the chunk keeps what it draws) and the rounded mesh builders.
export * from "../screens/live/arena/babylon.ts";
export { CreateCapsule } from "@babylonjs/core/Meshes/Builders/capsuleBuilder";
export { CreateSphere } from "@babylonjs/core/Meshes/Builders/sphereBuilder";
export { CreateDisc } from "@babylonjs/core/Meshes/Builders/discBuilder";
