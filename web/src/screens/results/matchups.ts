/**
 * The tabs of the Results screen, read from `GET /api/tournaments/{id}/results`.
 *
 * A tab is one matchup of the series (one tournament), in the order of the
 * API (oldest first). What a tab compares follows from the players of its
 * matchup (design/DESIGN.md §6.5, design/reference/04-results.dc.html):
 *
 * | Matchup | Tab | Series A (blue bars, the table) | Series B (muted bars) |
 * | --- | --- | --- | --- |
 * | Red AI vs Blue AI | Red AI vs Blue AI | Blue in this matchup | none |
 * | Red AI vs Blue runbook | Blue AI vs runbook | Blue AI in the Red AI vs Blue AI matchup | the runbook in this matchup |
 * | Random Red vs Blue AI | Red AI vs random | Blue in this matchup (against random Red) | Blue in the Red AI vs Blue AI matchup (against Red AI) |
 * | anything else | its name | Blue in this matchup | none |
 *
 * The Red AI vs Blue AI matchup is the reference of the two others, with
 * the player they share: the same Red model for the runbook, the same Blue
 * model for random Red, so that one side only differs. Without such a
 * matchup in the series, a tab shows its own matchup alone. The mockup gives
 * the first tab a "tournament average" as series B: the contract does not
 * define it (docs/read-api.md, open point 18), so that tab has one series.
 */
import { messages } from "../../i18n/index.ts";
import type {
  BluePlayer,
  DefenceStats,
  FaultKind,
  MatchupResults,
  RedPlayer,
  TournamentConfig,
  TournamentId,
  TournamentResults,
} from "../../types/index.ts";
import { advantage, catalogueOrder, type Advantage } from "./stats.ts";

const t = messages.results;

/** The three matchups of the evaluation, and the rest. */
export type MatchupShape =
  "ai_vs_ai" | "ai_vs_runbook" | "random_vs_ai" | "other";

export function shapeOf(config: TournamentConfig): MatchupShape {
  const red = config.red.kind;
  const blue = config.blue.kind;
  if (red === "ai" && blue === "ai") {
    return "ai_vs_ai";
  }
  if (red === "ai" && blue === "runbook") {
    return "ai_vs_runbook";
  }
  if (red === "random" && blue === "ai") {
    return "random_vs_ai";
  }
  return "other";
}

/** The model of a player; `null` for a baseline. */
function modelOf(player: RedPlayer | BluePlayer): string | null {
  return player.kind === "ai" ? player.model : null;
}

function sameModel(
  x: RedPlayer | BluePlayer,
  y: RedPlayer | BluePlayer,
): boolean {
  const model = modelOf(x);
  return model !== null && model === modelOf(y);
}

/**
 * The matchup `matchup` is compared with: the first Red AI vs Blue AI
 * matchup of the series that has the same Red model (for a runbook matchup)
 * or the same Blue model (for a random Red matchup). `null` for any other
 * matchup, or when the series has no such matchup.
 */
export function referenceOf(
  matchup: MatchupResults,
  matchups: readonly MatchupResults[],
): MatchupResults | null {
  const config = matchup.tournament.config;
  const candidates = matchups.filter(
    (other) =>
      other !== matchup && shapeOf(other.tournament.config) === "ai_vs_ai",
  );
  switch (shapeOf(config)) {
    case "ai_vs_runbook":
      return (
        candidates.find((other) =>
          sameModel(other.tournament.config.red, config.red),
        ) ?? null
      );
    case "random_vs_ai":
      return (
        candidates.find((other) =>
          sameModel(other.tournament.config.blue, config.blue),
        ) ?? null
      );
    default:
      return null;
  }
}

/** "Random Red vs Blue runbook": a matchup said by its players. */
export function playersLabel(config: TournamentConfig): string {
  const red =
    config.red.kind === "ai" ? t.players.red.ai : t.players.red.random;
  const blue =
    config.blue.kind === "ai" ? t.players.blue.ai : t.players.blue.runbook;
  return t.players.versus(red, blue);
}

/**
 * The label of each tab, in the order of `matchups`. One of the three
 * matchups of the evaluation, alone of its shape in the series, gets the
 * label of the design; any other gets the name of its tournament, or its
 * players. Labels that would still read the same are numbered from the
 * second one.
 */
export function tabLabels(matchups: readonly MatchupResults[]): string[] {
  const shapes = matchups.map((matchup) => shapeOf(matchup.tournament.config));
  const base = matchups.map((matchup, index) => {
    const shape = shapes[index] ?? "other";
    const alone = shapes.filter((other) => other === shape).length === 1;
    if (shape !== "other" && alone) {
      return t.matchups[shape].label;
    }
    return (
      matchup.tournament.config.name ?? playersLabel(matchup.tournament.config)
    );
  });
  return base.map((label, index) => {
    if (base.filter((other) => other === label).length === 1) {
      return label;
    }
    const position = base
      .slice(0, index + 1)
      .filter((other) => other === label).length;
    return position === 1 ? label : t.players.numbered(label, position);
  });
}

/** What a tab compares (see the table at the top of this file). */
export type Comparison = "single" | "defence" | "attack";

/** One of the two series of a tab. */
export type Series = {
  /** Its name in the legend of the bars. */
  label: string;
  matchup: MatchupResults;
};

export type MatchupTab = {
  /** The tournament of the tab. */
  id: TournamentId;
  matchup: MatchupResults;
  label: string;
  question: string;
  /** Whether the tournament of the tab is still being played. */
  running: boolean;
  /**
   * The shape of a matchup that is compared with the Red AI vs Blue AI
   * matchup, when the series has none to compare it with: the tab shows it
   * alone and says why.
   */
  unmatched: "ai_vs_runbook" | "random_vs_ai" | null;
  /** The subject of the tab: blue bars, the KPI cards, the table. */
  a: Series;
} & (
  | { comparison: "single"; b: null }
  | {
      comparison: "defence" | "attack";
      /** What series A is compared with: muted bars and the advantage. */
      b: Series;
    }
);

function blueLabel(config: TournamentConfig): string {
  return config.blue.kind === "ai" ? t.series.blueAi : t.series.runbook;
}

/** The tabs of `results`, one per matchup, in the order of the API. */
export function matchupTabs(results: TournamentResults): MatchupTab[] {
  const { matchups } = results;
  const labels = tabLabels(matchups);

  return matchups.map((matchup, index): MatchupTab => {
    const shape = shapeOf(matchup.tournament.config);
    const reference = referenceOf(matchup, matchups);
    const tab = {
      id: matchup.tournament.id,
      matchup,
      label: labels[index] ?? playersLabel(matchup.tournament.config),
      question:
        shape === "other"
          ? t.matchups.other.question
          : t.matchups[shape].question,
      running: matchup.tournament.status === "running",
    };

    if (shape === "ai_vs_runbook" && reference !== null) {
      return {
        ...tab,
        unmatched: null,
        comparison: "defence",
        a: { label: t.series.blueAi, matchup: reference },
        b: { label: t.series.runbook, matchup },
      };
    }
    if (shape === "random_vs_ai" && reference !== null) {
      return {
        ...tab,
        unmatched: null,
        comparison: "attack",
        a: { label: t.series.againstRandom, matchup },
        b: { label: t.series.againstRedAi, matchup: reference },
      };
    }
    return {
      ...tab,
      unmatched:
        shape === "ai_vs_runbook" || shape === "random_vs_ai" ? shape : null,
      comparison: "single",
      a: { label: blueLabel(matchup.tournament.config), matchup },
      b: null,
    };
  });
}

/** The query parameter of the tab on show: `?matchup=<tournament id>`. */
export const MATCHUP_PARAM = "matchup";

/**
 * The tab to show: the matchup named by `wanted` (the `matchup` parameter of
 * the URL), else the tournament the results were asked for, else the first.
 */
export function selectedTab(
  tabs: readonly MatchupTab[],
  requested: TournamentId,
  wanted: string | null,
): MatchupTab | null {
  return (
    tabs.find((tab) => tab.id === wanted) ??
    tabs.find((tab) => tab.id === requested) ??
    tabs[0] ??
    null
  );
}

/** One row of the bars and of the table: a kind of fault and both series. */
export type FaultRow = {
  kind: FaultKind;
  /** Series A against this kind; `null` when its tournament does not list it. */
  a: DefenceStats | null;
  /** Series B against this kind; `null` without series B, or when not listed. */
  b: DefenceStats | null;
  /** `null` without series B, or when one of the two has no round of it. */
  advantage: Advantage | null;
};

/**
 * One row per kind of fault listed by either series, in the order of the
 * catalogue. The API lists every kind a configuration allows, zeros
 * included.
 */
export function faultRows(tab: MatchupTab): FaultRow[] {
  const statsOf = (series: Series | null) =>
    new Map(
      (series?.matchup.by_fault ?? []).map((row) => [row.kind, row.stats]),
    );
  const a = statsOf(tab.a);
  const b = statsOf(tab.b);
  const kinds = [...new Set([...a.keys(), ...b.keys()])].sort(
    (x, y) => catalogueOrder(x) - catalogueOrder(y),
  );

  return kinds.map((kind) => {
    const ofA = a.get(kind) ?? null;
    const ofB = b.get(kind) ?? null;
    return {
      kind,
      a: ofA,
      b: ofB,
      advantage: ofA !== null && ofB !== null ? advantage(ofA, ofB) : null,
    };
  });
}

/** The line above the title: the series, its matchups and its rounds. */
export type Overview = {
  /** The series, or the name of a tournament that stands alone. */
  name: string | null;
  isSeries: boolean;
  matchups: number;
  /** Rounds finished, over every matchup. */
  played: number;
  /** Rounds the configurations ask for, over every matchup. */
  total: number;
};

export function overviewOf(results: TournamentResults): Overview {
  const requested =
    results.matchups.find(
      (matchup) => matchup.tournament.id === results.tournament_id,
    ) ?? results.matchups[0];
  const config = requested?.tournament.config;
  const series = config?.series ?? null;
  return {
    name: series ?? config?.name ?? null,
    isSeries: series !== null,
    matchups: results.matchups.length,
    played: results.matchups.reduce(
      (sum, matchup) => sum + matchup.rounds_finished,
      0,
    ),
    total: results.matchups.reduce(
      (sum, matchup) => sum + matchup.tournament.config.rounds,
      0,
    ),
  };
}

/** Whether a matchup of the results is still being played. */
export function isRunning(results: TournamentResults): boolean {
  return results.matchups.some(
    (matchup) => matchup.tournament.status === "running",
  );
}

/** A matchup of a tab that is not finished, and how far it got. */
export type MatchupStatus = {
  id: TournamentId;
  status: "running" | "stopped";
  /** Its tab label. */
  label: string;
  finished: number;
  total: number;
  reason: string | null;
};

/**
 * The matchups of `tab` that are not finished, its own first: the numbers
 * of a running one still move, those of a stopped one never will be
 * complete.
 */
export function statusesOf(
  tab: MatchupTab,
  tabs: readonly MatchupTab[],
): MatchupStatus[] {
  const involved = [tab.matchup, tab.a.matchup, tab.b?.matchup ?? null];
  const seen = new Set<TournamentId>();
  const statuses: MatchupStatus[] = [];
  for (const matchup of involved) {
    if (matchup === null || seen.has(matchup.tournament.id)) {
      continue;
    }
    seen.add(matchup.tournament.id);
    const { status, config, stop_reason } = matchup.tournament;
    if (status === "finished") {
      continue;
    }
    statuses.push({
      id: matchup.tournament.id,
      status,
      label:
        tabs.find((other) => other.id === matchup.tournament.id)?.label ??
        playersLabel(config),
      finished: matchup.rounds_finished,
      total: config.rounds,
      reason: stop_reason,
    });
  }
  return statuses;
}
