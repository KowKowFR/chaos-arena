// Types of the JSON the referee sends, shared with the Rust workspace.
//
// Import them from here, never from `./generated/` directly: that directory is
// rewritten by `cargo test -p common` and its layout follows the Rust types.
export type * from "./generated/index.ts";
export { faultsOf, isCombined } from "./attack.ts";
