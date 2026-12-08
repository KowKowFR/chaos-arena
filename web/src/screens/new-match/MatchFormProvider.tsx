import { useMemo, useState, type ReactNode } from "react";
import type { ModelCatalogue } from "../../types/index.ts";
import { matchFormFrom } from "./matchForm.ts";
import { MatchFormContext, type MatchFormStore } from "./matchFormContext.ts";

interface MatchFormProviderProps {
  /** From `useModels()`. */
  catalogue: ModelCatalogue;
  children: ReactNode;
}

/**
 * Holds the form of the New match screen, starting from the default
 * configuration of `catalogue`.
 *
 * The form is built once. A newer catalogue (a refresh) changes what is
 * offered and available, never the choices already made.
 */
export function MatchFormProvider({
  catalogue,
  children,
}: MatchFormProviderProps) {
  const [form, setForm] = useState(() => matchFormFrom(catalogue));
  const store = useMemo<MatchFormStore>(
    () => ({ form, update: setForm, catalogue }),
    [form, catalogue],
  );

  return <MatchFormContext value={store}>{children}</MatchFormContext>;
}
