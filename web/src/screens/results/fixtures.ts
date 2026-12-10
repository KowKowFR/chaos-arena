/**
 * Results documents for the tests of the Results screen: the sample the Rust
 * serializer wrote, and builders for the cases it does not cover. Not part
 * of the app.
 */
import { samples } from "../../types/generated/samples.ts";
import type {
  AttackStats,
  BluePlayer,
  DefenceStats,
  FaultKind,
  HeadToHead,
  MatchupResults,
  RedPlayer,
  RoundOutcome,
  RoundSummary,
  Side,
  TournamentConfig,
  TournamentResults,
  TournamentStatus,
  UsageTotals,
} from "../../types/index.ts";

/** A sample, as a response arrives: parsed JSON of the declared type. */
export function received<T>(sample: unknown): T {
  return JSON.parse(JSON.stringify(sample)) as T;
}

/**
 * The sample of `GET /api/tournaments/{id}/results`: the series
 * `december-eval`, with a finished Red AI vs Blue runbook matchup (two
 * rounds of `pod_kill`) and the requested Red AI vs Blue AI matchup, still
 * running (a `pod_kill` won, a `packet_loss` lost, round 3 in play).
 */
export const sampleResults = received<TournamentResults>(
  samples.TournamentResults[0],
);

export const SAMPLE_AI = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";
export const SAMPLE_RUNBOOK = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d20";
/** The round the sample lost: round 2 of the running matchup. */
export const SAMPLE_LOST_ROUND = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d12";

/** The sample with every matchup over: nothing to poll. */
export const finishedSampleResults: TournamentResults = {
  ...sampleResults,
  matchups: sampleResults.matchups.map((matchup) => ({
    ...matchup,
    tournament: {
      ...matchup.tournament,
      status: "finished",
      ended_at: "2026-12-07T18:00:00Z",
    },
  })),
};

export const ALL_FAULTS: readonly FaultKind[] = [
  "pod_kill",
  "network_latency",
  "packet_loss",
  "http_error",
  "cpu_stress",
  "memory_stress",
  "bad_config",
  "scale_to_zero",
];

export const players = {
  redAi: {
    kind: "ai",
    model: "claude-sonnet-5-5",
    connection: "api_credits",
  },
  random: { kind: "random", seed: 42 },
  blueAi: { kind: "ai", model: "claude-opus-5-5", connection: "api_credits" },
  runbook: { kind: "runbook" },
} satisfies Record<string, RedPlayer | BluePlayer>;

/** Statistics of `rounds` counted rounds, `resolved` of them resolved. */
export function stats(
  resolved: number,
  rounds: number,
  extra: Partial<DefenceStats> = {},
): DefenceStats {
  return {
    rounds,
    resolved,
    detected: 0,
    detection_median_ms: null,
    diagnosed: resolved,
    recovery_median_ms: null,
    useless_actions: 0,
    blue_tokens: 0,
    blue_tokens_per_resolved_round: null,
    ...extra,
  };
}

const NO_USAGE: UsageTotals = {
  calls: 0,
  input_tokens: 0,
  output_tokens: 0,
  cache_creation_input_tokens: 0,
  cache_read_input_tokens: 0,
  total_tokens: 0,
  duration_ms: 0,
  cost_micro_usd: 0,
};

/** The id `round` gives to round `number` of a tournament. */
export function roundId(tournamentId: string, number: number): string {
  return `${tournamentId}-round-${number}`;
}

/** The outcome that goes with the winner of a round (RoundOutcome). */
const OUTCOME_OF: Record<Side | "none" | "playing", RoundOutcome | null> = {
  blue: "recovered",
  red: "in_progress_timed_out",
  none: "open_timed_out",
  playing: null,
};

/** A finished round, or one in play when `winner` is `"playing"`. */
export function round(
  tournamentId: string,
  number: number,
  winner: Side | "none" | "playing",
): RoundSummary {
  const finished = winner !== "playing";
  return {
    round: {
      id: roundId(tournamentId, number),
      tournament_id: tournamentId,
      number,
      phase: finished ? "finished" : "in_progress",
      score: { red: 0, blue: 0 },
      winner: winner === "red" || winner === "blue" ? winner : null,
      opened_at: "2026-12-07T14:45:00Z",
      finished_at: finished ? "2026-12-07T14:50:00Z" : null,
    },
    outcome: OUTCOME_OF[winner],
    attack: null,
    attack_effective: null,
    detection_ms: null,
    recovery_ms: null,
    diagnoses: [],
    useless_actions: 0,
    usage: { red: NO_USAGE, blue: NO_USAGE, total: NO_USAGE },
    players: null,
    attack_ms: null,
    defence_ms: null,
  };
}

type MatchupInit = {
  id: string;
  red: RedPlayer;
  blue: BluePlayer;
  name?: string | null;
  series?: string | null;
  status?: TournamentStatus;
  stopReason?: string | null;
  configRounds?: number;
  /** Statistics per kind; the kinds left out have zeros. */
  byFault?: Partial<Record<FaultKind, DefenceStats>>;
  /** Defaults to the sums of `byFault`, without medians. */
  overall?: Partial<DefenceStats>;
  roundsFinished?: number;
  roundsWon?: { red: number; blue: number; none: number };
  score?: { red: number; blue: number };
  red_?: Partial<AttackStats>;
  rounds?: RoundSummary[];
  /** The two models swap sides every round. */
  alternateRoles?: boolean;
  headToHead?: HeadToHead | null;
};

/** A matchup whose numbers are the given ones (not checked against rounds). */
export function matchup({
  id,
  red,
  blue,
  name = null,
  series = "eval",
  status = "finished",
  stopReason = null,
  configRounds = 20,
  byFault = {},
  overall = {},
  roundsFinished,
  roundsWon = { red: 0, blue: 0, none: 0 },
  score = { red: 0, blue: 0 },
  red_ = {},
  rounds = [],
  alternateRoles = false,
  headToHead = null,
}: MatchupInit): MatchupResults {
  const rows = ALL_FAULTS.map((kind) => ({
    kind,
    stats: byFault[kind] ?? stats(0, 0),
  }));
  const sum = (field: "rounds" | "resolved" | "detected" | "diagnosed") =>
    rows.reduce((total, row) => total + row.stats[field], 0);
  const counted = sum("rounds");

  return {
    tournament: {
      id,
      config: {
        name,
        series,
        red,
        blue,
        rounds: configRounds,
        max_round_duration_ms: 600_000,
        blue_budget: { tool_calls: 30, actions: 4 },
        faults: [...ALL_FAULTS],
        alternate_roles: alternateRoles,
        rules: {
          preset: "standard",
          max_faults: 2,
          intensity: "full",
          referee_repairs: true,
          relaxed_pairs: false,
        },
      } satisfies TournamentConfig,
      status,
      created_at: "2026-12-07T09:00:00Z",
      ended_at: status === "running" ? null : "2026-12-07T12:00:00Z",
      stop_reason: status === "stopped" ? stopReason : null,
    },
    rounds_finished: roundsFinished ?? counted,
    rounds_won: roundsWon,
    score,
    overall: {
      ...stats(sum("resolved"), counted, {
        detected: sum("detected"),
        diagnosed: sum("diagnosed"),
      }),
      ...overall,
    },
    by_fault: rows,
    red: {
      attacks_by_target: {},
      favourite_target: null,
      ineffective_attacks: 0,
      combined_attacks: 0,
      ...red_,
    },
    usage: { red: NO_USAGE, blue: NO_USAGE, total: NO_USAGE },
    rounds,
    head_to_head: headToHead,
  };
}

/** The results document of `requested`, with `matchups` as its series. */
export function results(
  requested: string,
  matchups: MatchupResults[],
): TournamentResults {
  return { tournament_id: requested, matchups };
}

export const IDS = {
  ai: "00000000-0000-4000-8000-0000000000a1",
  runbook: "00000000-0000-4000-8000-0000000000b2",
  random: "00000000-0000-4000-8000-0000000000c3",
  other: "00000000-0000-4000-8000-0000000000d4",
};
