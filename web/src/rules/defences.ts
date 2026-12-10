import type { Defences, FaultKind, Service } from "../types/index.ts";

/** The preventive defences, in the order the screens show them. */
export const DEFENCE_KEYS = [
  "spare_copies",
  "notify_queue",
  "config_guard",
] as const satisfies readonly (keyof Defences)[];

export type DefenceKey = (typeof DEFENCE_KEYS)[number];

/** No defence: what a configuration without `defences` means. */
export const NO_DEFENCES: Defences = {
  spare_copies: false,
  notify_queue: false,
  config_guard: false,
};

/** Every defence. */
export const ALL_DEFENCES: Defences = {
  spare_copies: true,
  notify_queue: true,
  config_guard: true,
};

/** The defences that are on, in screen order. */
export function defencesOn(defences: Defences | undefined): DefenceKey[] {
  return DEFENCE_KEYS.filter((key) => defences?.[key] === true);
}

/**
 * Whether `defences` keep `fault` on `target` from doing harm, as the
 * referee reads them (`Defences::parries` in `common`).
 */
export function parries(
  defences: Defences | undefined,
  fault: FaultKind,
  target: Service,
): boolean {
  if (defences === undefined) {
    return false;
  }
  if (target === "notifier" && defences.notify_queue) {
    return true;
  }
  if (target === "tasks" && defences.spare_copies) {
    return true;
  }
  if (
    target === "gateway" &&
    defences.spare_copies &&
    (fault === "pod_kill" || fault === "scale_to_zero")
  ) {
    return true;
  }
  return defences.config_guard && fault === "bad_config";
}

/** The defences that parry `fault` on any service. */
export function parriedBy(fault: FaultKind): DefenceKey[] {
  const services: Service[] = ["gateway", "tasks", "notifier"];
  return DEFENCE_KEYS.filter((key) =>
    services.some((service) =>
      parries({ ...NO_DEFENCES, [key]: true }, fault, service),
    ),
  );
}
