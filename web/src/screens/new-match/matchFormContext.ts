import { createContext, use } from "react";
import type { ModelCatalogue } from "../../types/index.ts";
import type { MatchForm } from "./matchForm.ts";

export interface MatchFormStore {
  /** The current choices. */
  form: MatchForm;
  /** Replaces the form with the result of `change`, a pure function of the current form. */
  update: (change: (form: MatchForm) => MatchForm) => void;
  /**
   * The model catalogue, as last loaded: the models and connections that
   * exist and are available, and the numbers of the estimate.
   */
  catalogue: ModelCatalogue;
}

export const MatchFormContext = createContext<MatchFormStore | null>(null);

/**
 * The form of the New match screen, shared by its sections. Change it with
 * the pure functions of matchForm.ts: `update((form) => withConnection(form, mode))`.
 */
export function useMatchForm(): MatchFormStore {
  const store = use(MatchFormContext);
  if (!store) {
    throw new Error("useMatchForm must be used inside <MatchFormProvider>");
  }
  return store;
}
