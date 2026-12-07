// Every user-facing string of the product lives here, so another language
// can be added later by providing the same shape.
export const en = {
  app: {
    name: "Chaos Arena",
    tagline: "Red injects faults, Blue fixes them, the referee keeps score.",
  },
  theme: {
    // Accessible name of the theme toggle; its pressed state says whether dark is on.
    darkToggle: "Dark theme",
  },
};

export type Messages = typeof en;
