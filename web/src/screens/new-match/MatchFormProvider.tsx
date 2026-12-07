import { useMemo, useState, type ReactNode } from "react";
import { defaultMatchForm } from "./matchForm.ts";
import { MatchFormContext, type MatchFormStore } from "./matchFormContext.ts";

/** Holds the form of the New match screen, starting from the defaults. */
export function MatchFormProvider({ children }: { children: ReactNode }) {
  const [form, setForm] = useState(defaultMatchForm);
  const store = useMemo<MatchFormStore>(
    () => ({ form, update: setForm }),
    [form],
  );

  return <MatchFormContext value={store}>{children}</MatchFormContext>;
}
