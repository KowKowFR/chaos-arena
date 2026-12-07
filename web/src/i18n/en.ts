// Every user-facing string of the product lives here, so another language
// can be added later by providing the same shape.
//
// The shell owns the first sections. Each screen then owns one section,
// named after its folder in src/screens/: add the strings of a screen inside
// its own section only, and keep its `title` (the route table uses it as the
// document title).
export const en = {
  app: {
    name: "Chaos Arena",
    tagline: "Red injects faults, Blue fixes them, the referee keeps score.",
  },

  theme: {
    // Accessible name of the icon-only toggle; its pressed state says whether dark is on.
    darkToggle: "Dark theme",
    // Labelled toggle (sidebar): the label names the theme the click leads to.
    switchToDark: "Dark mode",
    switchToLight: "Light mode",
  },

  // Sidebar and top navigation.
  nav: {
    label: "Main",
    skipToContent: "Skip to content",
    newMatch: "New match",
    live: "Live",
    tournaments: "Tournaments",
    replays: "Replays",
    usage: "Usage",
    brand: "Brand",
    startMatch: "Start a match",
  },

  // Cluster status card of the sidebar.
  cluster: {
    ready: "Cluster ready",
    detail: "k3d · arena · SLO green",
    sample: "Sample data",
  },

  // Shown when a screen fails to load or to render.
  error: {
    title: "Something went wrong",
    text: "This screen could not be displayed. Reloading the page usually fixes it.",
    reload: "Reload the page",
    backHome: "Back to home",
  },

  // --- Home (src/screens/home) ---
  home: {
    title: "Home",
  },

  // --- New match (src/screens/new-match) ---
  newMatch: {
    title: "New match",
  },

  // --- Live (src/screens/live) ---
  live: {
    title: "Live",
  },

  // --- Results (src/screens/results) ---
  results: {
    title: "Results",
  },

  // --- Replay (src/screens/replay) ---
  replay: {
    title: "Replay",
  },

  // --- Usage (src/screens/usage) ---
  usage: {
    title: "Usage",
  },

  // --- Brand (src/screens/brand): internal page showing the design tokens ---
  brand: {
    title: "Brand",
    colorsTitle: "Colors",
    typographyTitle: "Typography",
    colors: {
      bg: "Page background",
      sf: "Cards and panels",
      sf2: "Insets and tracks",
      bd: "Borders and grid lines",
      tx: "Primary text",
      mu: "Secondary text",
      re: "Red side, errors",
      bl: "Blue side, main series",
      gr: "Healthy, allowed",
      am: "Thresholds, sample data",
      reS: "Red tint",
      blS: "Blue tint",
    },
    sansCaption: "Geist: titles, interface, scores",
    sansWeights: {
      regular: "Regular 400",
      medium: "Medium 500",
      semibold: "Semibold 600",
      bold: "Bold 700",
    },
    monoCaption: "Geist Mono: logs, commands, clocks",
    monoSamples: {
      regular: "declare(tasks)",
      medium: "p95 612 ms",
    },
    numbersCaption: "Tabular numbers: counters keep their width",
    numbersSamples: ["07:41 of 10:00", "01:17 of 10:00"],
  },

  // --- Not found (src/screens/not-found) ---
  notFound: {
    title: "Page not found",
    text: "This address does not match any screen.",
    backHome: "Back to home",
  },
};

export type Messages = typeof en;
