// Helpers on Red's attack, which may combine two faults (issue #208): the
// first fault is written in the fields of the attack itself, the second, for
// a combined attack, in `second`.
import type { Attack, Fault } from "./generated/index.ts";

/** The faults of `attack`, the first one first: one, or two when combined. */
export function faultsOf(
  attack: Pick<Attack, "kind" | "target" | "intensity" | "second">,
): Fault[] {
  const first: Fault = {
    kind: attack.kind,
    target: attack.target,
    intensity: attack.intensity,
  };
  return attack.second === undefined ? [first] : [first, attack.second];
}

/** Whether `attack` combines two faults. */
export function isCombined(attack: Pick<Attack, "second">): boolean {
  return attack.second !== undefined;
}
