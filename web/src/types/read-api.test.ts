import { describe, expect, expectTypeOf, it } from "vitest";
import { samples } from "./generated/samples.ts";
import type {
  Actor,
  AiPlayer,
  Attack,
  AttackStats,
  BluePlayer,
  Connection,
  CreditBalance,
  CreditBudget,
  DefenceStats,
  ErrorBody,
  ErrorCode,
  FaultKind,
  ModelCatalogue,
  ModelSpeed,
  RedPlayer,
  RoundLog,
  RoundOutcome,
  RoundStep,
  RoundSummary,
  Service,
  Side,
  Tournament,
  TournamentConfig,
  TournamentId,
  TournamentResults,
  TournamentStatus,
  UsageBucket,
  UsageBySide,
  UsagePeriod,
  UsageQuery,
  UsageReport,
  UsageTotals,
} from "./index.ts";

// The samples of the read API are JSON written by the Rust serializer, like
// the others: `tsc -b` already proves that each one satisfies its generated
// type. These tests add what a sample cannot show on its own: that the
// unions narrow, that nothing is wider than intended, that the secret of a
// running round is kept, and that the two rules the UI applies itself (the
// estimate of the New match screen and the advantage of the Results screen)
// can be written against these types.

function unreachable(value: never): never {
  throw new Error(`unhandled value: ${JSON.stringify(value)}`);
}

/** Parses a response body the way the API layer does. */
function parse<T>(body: string): T {
  return JSON.parse(body) as T;
}

/**
 * Reads a sample the way the app reads a response: as parsed JSON of the
 * declared type. `samples.ts` has already checked every sample against its
 * binding; the type TypeScript infers for a list of different literals is
 * narrower than the binding and cannot always be widened back to it.
 */
function received<T>(sample: unknown): T {
  return parse<T>(JSON.stringify(sample));
}

/** Every number found in a JSON value, however deep. */
function numbersIn(value: unknown): number[] {
  if (typeof value === "number") {
    return [value];
  }
  if (typeof value === "object" && value !== null) {
    return Object.values(value).flatMap(numbersIn);
  }
  return [];
}

function redLabel(player: RedPlayer): string {
  switch (player.kind) {
    case "ai":
      return `${player.model} on ${player.connection}`;
    case "random":
      return `random, seed ${player.seed ?? "drawn by the referee"}`;
    default:
      return unreachable(player);
  }
}

function blueLabel(player: BluePlayer): string {
  switch (player.kind) {
    case "ai":
      return `${player.model} on ${player.connection}`;
    case "runbook":
      return "runbook";
    default:
      return unreachable(player);
  }
}

/** One line per step of a replay; reads the fields after narrowing. */
function headline(step: RoundStep): string {
  switch (step.type) {
    case "attack":
      return `${step.actor} attacks ${step.attack.target} with ${step.attack.kind}`;
    case "tool_call": {
      const outcome = step.result?.diagnosis?.outcome;
      const note = step.useless ? " (useless)" : "";
      return `${step.call.side} calls ${step.call.tool}${outcome ? `: ${outcome}` : ""}${note}`;
    }
    case "finished":
      return `${step.actor} ends the round: ${step.outcome}`;
    default:
      return unreachable(step);
  }
}

/**
 * The summary bar of the New match screen, as `ModelCatalogue::estimate`
 * defines it.
 */
function estimate(catalogue: ModelCatalogue, config: TournamentConfig) {
  const share = (side: Side): number | null => {
    const player = config[side];
    if (player.kind !== "ai" || player.connection !== "api_credits") {
      return 0;
    }
    const model = catalogue.models.find((model) => model.id === player.model);
    const cost =
      side === "red"
        ? model?.round_cost_as_red_micro_usd
        : model?.round_cost_as_blue_micro_usd;
    return cost ?? null;
  };
  const red = share("red");
  const blue = share("blue");
  const round = catalogue.round_duration_estimate_ms;

  return {
    duration_ms: round === null ? null : config.rounds * round,
    credits_micro_usd:
      red === null || blue === null ? null : config.rounds * (red + blue),
  };
}

/**
 * The advantage pill of the Results screen, as
 * `DefenceStats::compare_resolution` defines it.
 */
function advantage(
  subject: DefenceStats,
  reference: DefenceStats,
): "subject" | "reference" | "tie" | null {
  if (subject.rounds === 0 || reference.rounds === 0) {
    return null;
  }
  const ours = subject.resolved * reference.rounds;
  const theirs = reference.resolved * subject.rounds;
  if (ours === theirs) {
    return "tie";
  }
  return ours > theirs ? "subject" : "reference";
}

describe("tournament configuration", () => {
  it("narrows a player on its kind", () => {
    expect(samples.RedPlayer.map(redLabel)).toEqual([
      "claude-sonnet-5-5 on api_credits",
      "random, seed 42",
      "random, seed drawn by the referee",
    ]);
    expect(samples.BluePlayer.map(blueLabel)).toEqual([
      "llama3.3 on local_ollama",
      "runbook",
    ]);
  });

  it("has a baseline for its own side only", () => {
    expectTypeOf<{ kind: "runbook" }>().toExtend<BluePlayer>();
    expectTypeOf<{ kind: "runbook" }>().not.toExtend<RedPlayer>();
    expectTypeOf<{ kind: "random"; seed: null }>().toExtend<RedPlayer>();
    expectTypeOf<{ kind: "random"; seed: null }>().not.toExtend<BluePlayer>();

    expectTypeOf<RedPlayer["kind"]>().toEqualTypeOf<"ai" | "random">();
    expectTypeOf<BluePlayer["kind"]>().toEqualTypeOf<"ai" | "runbook">();
    expectTypeOf<(typeof samples.RedPlayer)[number]["kind"]>().toEqualTypeOf<
      RedPlayer["kind"]
    >();
    expectTypeOf<(typeof samples.BluePlayer)[number]["kind"]>().toEqualTypeOf<
      BluePlayer["kind"]
    >();
  });

  it("gives a model and a connection to an AI player, and to no baseline", () => {
    expectTypeOf<Extract<RedPlayer, { kind: "ai" }>>().toExtend<AiPlayer>();
    expectTypeOf<Extract<BluePlayer, { kind: "ai" }>>().toExtend<AiPlayer>();
    expectTypeOf<{ kind: "ai" }>().not.toExtend<RedPlayer>();
    expectTypeOf<{ kind: "ai"; model: string }>().not.toExtend<BluePlayer>();
    expectTypeOf<AiPlayer["model"]>().toEqualTypeOf<string>();
    expectTypeOf<AiPlayer["connection"]>().toEqualTypeOf<Connection>();

    const runbook: BluePlayer = samples.BluePlayer[1];
    // @ts-expect-error -- a baseline has no model
    expect(runbook.model).toBeUndefined();
  });

  it("always carries every rule", () => {
    expectTypeOf<TournamentConfig["name"]>().toEqualTypeOf<string | null>();
    expectTypeOf<TournamentConfig["series"]>().toEqualTypeOf<string | null>();
    expectTypeOf<TournamentConfig["rounds"]>().toEqualTypeOf<number>();
    expectTypeOf<
      TournamentConfig["max_round_duration_ms"]
    >().toEqualTypeOf<number>();
    expectTypeOf<TournamentConfig["faults"]>().toEqualTypeOf<FaultKind[]>();
    expectTypeOf<
      TournamentConfig["alternate_roles"]
    >().toEqualTypeOf<boolean>();
    expectTypeOf<TournamentConfig["blue_budget"]>().toEqualTypeOf<{
      tool_calls: number;
      actions: number;
    }>();

    for (const config of samples.TournamentConfig) {
      expect(Object.keys(config)).toEqual([
        "name",
        "series",
        "red",
        "blue",
        "rounds",
        "max_round_duration_ms",
        "blue_budget",
        "faults",
        "alternate_roles",
        "rules",
      ]);
      expect(config.faults).toEqual(samples.FaultKind);
      expect(config.blue_budget).toEqual({ tool_calls: 30, actions: 4 });
    }
  });

  it("describes the three matchups of the evaluation", () => {
    const matchups = samples.TournamentConfig.map(
      (config: TournamentConfig) => `${config.red.kind} vs ${config.blue.kind}`,
    );

    expect(matchups).toEqual(["ai vs ai", "ai vs runbook", "random vs ai"]);
    expect(new Set(samples.TournamentConfig.map((c) => c.series)).size).toBe(1);
  });
});

describe("model catalogue", () => {
  const [catalogue] = samples.ModelCatalogue;

  it("offers the default configuration it carries", () => {
    const { default_config: config, models } = catalogue;
    const ids = models.map((model) => model.id);

    expect(new Set(ids).size).toBe(ids.length);
    for (const side of samples.Side) {
      const player: RedPlayer | BluePlayer = config[side];
      if (player.kind !== "ai") {
        throw new Error("the default match is played by two models");
      }
      const model = models.find((model) => model.id === player.model);
      expect(model?.connections).toContain(player.connection);
    }
    expect(catalogue.connections.map((info) => info.connection)).toEqual(
      samples.Connection,
    );
  });

  it("lets the UI compute the estimate of the summary bar", () => {
    const [ai, runbook] = samples.TournamentConfig;

    // Red on Sonnet (80 000 per round), Blue on Opus (430 000 per round).
    expect(estimate(catalogue, ai)).toEqual({
      duration_ms: 20 * 1_080_000,
      credits_micro_usd: 20 * (80_000 + 430_000),
    });
    // A baseline consumes nothing.
    expect(estimate(catalogue, runbook).credits_micro_usd).toBe(20 * 80_000);
  });

  it("has no estimate without the numbers of the referee", () => {
    const local: TournamentConfig = {
      ...samples.TournamentConfig[0],
      red: { kind: "ai", model: "llama3.3", connection: "api_credits" },
    };
    const silent: ModelCatalogue = {
      ...catalogue,
      round_duration_estimate_ms: null,
    };

    expectTypeOf<ModelCatalogue["round_duration_estimate_ms"]>().toEqualTypeOf<
      number | null
    >();
    expect(estimate(silent, local)).toEqual({
      duration_ms: null,
      credits_micro_usd: null,
    });
  });
});

describe("tournament", () => {
  it("has the status that goes with its end and its stop reason", () => {
    expectTypeOf<Tournament["id"]>().toEqualTypeOf<TournamentId>();
    expectTypeOf<Tournament["created_at"]>().toEqualTypeOf<string>();
    expectTypeOf<Tournament["ended_at"]>().toEqualTypeOf<string | null>();
    expectTypeOf<Tournament["stop_reason"]>().toEqualTypeOf<string | null>();

    const statusOf = (tournament: Tournament): TournamentStatus => {
      if (tournament.ended_at === null) {
        return "running";
      }
      return tournament.stop_reason === null ? "finished" : "stopped";
    };

    expect(samples.Tournament.map((tournament) => tournament.status)).toEqual(
      samples.TournamentStatus,
    );
    for (const tournament of samples.Tournament) {
      expect(tournament.status).toBe(statusOf(tournament));
    }
  });
});

describe("secrecy", () => {
  it("types the answer sheet as absent until the round is finished", () => {
    expectTypeOf<RoundSummary["attack"]>().toEqualTypeOf<Attack | null>();
    expectTypeOf<
      RoundSummary["outcome"]
    >().toEqualTypeOf<RoundOutcome | null>();
    expectTypeOf<RoundSummary["attack_effective"]>().toEqualTypeOf<
      boolean | null
    >();
    expectTypeOf<RoundLog["analysis"]>().toEqualTypeOf<string | null>();
  });

  it("never carries the attack of a round that is being played", () => {
    const summaries = received<RoundSummary[]>([
      ...samples.RoundSummary,
      ...samples.RoundLog.map((log) => log.summary),
      ...samples.TournamentResults.flatMap((results) =>
        results.matchups.flatMap((matchup): unknown[] => matchup.rounds),
      ),
      ...samples.UsageReport.flatMap((report) => report.rounds),
    ]);
    const running = summaries.filter(
      (summary) => summary.round.phase !== "finished",
    );

    expect(running.length).toBeGreaterThan(3);
    for (const summary of running) {
      expect(summary).toHaveProperty("attack", null);
      expect(summary).toHaveProperty("outcome", null);
      expect(summary).toHaveProperty("attack_effective", null);
    }
    expect(summaries.some((summary) => summary.attack !== null)).toBe(true);
  });

  it("serves only Blue's steps while the round is being played", () => {
    const [finished, running] = received<RoundLog[]>(samples.RoundLog);

    expect(finished.summary.round.phase).toBe("finished");
    expect(new Set(finished.steps.map((step) => step.actor))).toEqual(
      new Set(samples.Actor),
    );

    expect(running.summary.round.phase).toBe("in_progress");
    expect(running.steps.length).toBeGreaterThan(0);
    for (const step of running.steps) {
      expect(step.actor).toBe("blue");
      expect(step.type).toBe("tool_call");
    }
    expect(running.analysis).toBeNull();
  });
});

describe("round log", () => {
  it("narrows a step on its type", () => {
    const [finished] = received<RoundLog[]>(samples.RoundLog);

    expect(finished.steps.map(headline)).toEqual([
      "red attacks notifier with packet_loss",
      "blue calls promql",
      "blue calls restart (useless)",
      "blue calls declare: partial",
      "blue calls declare: wrong",
      "referee ends the round: in_progress_timed_out",
    ]);
  });

  it("narrows a step parsed from a response body", () => {
    const step = parse<RoundStep>(
      '{"at":"2026-12-07T14:54:00Z","offset_ms":120000,"actor":"blue",' +
        '"reasoning":"","score":{"red":20,"blue":0},"type":"tool_call",' +
        '"call":{"id":"0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02","side":"blue",' +
        '"tool":"scale","args":{"replicas":40},"verdict":{"status":"refused",' +
        '"reason":"out_of_bounds","message":"replicas must be between 1 and 5"}},' +
        '"result":null,"useless":false}',
    );

    if (step.type !== "tool_call") {
      throw new Error("expected a tool call");
    }
    expectTypeOf(step.result).toExtend<object | null>();
    expect(step.result).toBeNull();
    expect(step.call.verdict.status).toBe("refused");
    expect(headline(step)).toBe("blue calls scale");
  });

  it("does not give access to the fields of a step before narrowing", () => {
    const [step] = received<RoundStep[]>(samples.RoundStep);

    // @ts-expect-error -- `call` only exists on a `tool_call` step
    expect(step.call).toBeUndefined();
    expect(step.type).toBe("attack");
  });

  it("is one flat object: the common fields next to `type`", () => {
    expectTypeOf<RoundStep["actor"]>().toEqualTypeOf<Actor>();
    expectTypeOf<RoundStep["type"]>().toEqualTypeOf<
      "attack" | "tool_call" | "finished"
    >();
    expectTypeOf<(typeof samples.RoundStep)[number]["type"]>().toEqualTypeOf<
      RoundStep["type"]
    >();
    expectTypeOf<(typeof samples.StepDetail)[number]["type"]>().toEqualTypeOf<
      RoundStep["type"]
    >();

    for (const step of samples.RoundStep) {
      expect(Object.keys(step).slice(0, 7)).toEqual([
        "at",
        "offset_ms",
        "actor",
        "reasoning",
        "score",
        "model_ms",
        "type",
      ]);
    }
  });

  it("puts the steps on the round clock", () => {
    for (const log of samples.RoundLog) {
      const opened = new Date(log.summary.round.opened_at).getTime();
      for (const step of log.steps) {
        expect(new Date(step.at).getTime() - opened).toBe(step.offset_ms);
        expect(step.offset_ms).toBeLessThanOrEqual(log.max_round_duration_ms);
      }
    }
  });
});

describe("results", () => {
  const [results]: TournamentResults[] = samples.TournamentResults;

  it("holds the requested tournament among the matchups of its series", () => {
    const ids = results.matchups.map((matchup) => matchup.tournament.id);
    const series = results.matchups.map(
      (matchup) => matchup.tournament.config.series,
    );

    expect(ids).toContain(results.tournament_id);
    expect(new Set(series)).toEqual(new Set(["december-eval"]));
  });

  it("sends rates as two counts and medians as nullable milliseconds", () => {
    expectTypeOf<DefenceStats["rounds"]>().toEqualTypeOf<number>();
    expectTypeOf<DefenceStats["resolved"]>().toEqualTypeOf<number>();
    expectTypeOf<DefenceStats["detection_median_ms"]>().toEqualTypeOf<
      number | null
    >();
    expectTypeOf<DefenceStats["recovery_median_ms"]>().toEqualTypeOf<
      number | null
    >();
    expectTypeOf<
      DefenceStats["blue_tokens_per_resolved_round"]
    >().toEqualTypeOf<number | null>();

    const [played, empty] = samples.DefenceStats;
    expect(played.resolved).toBeLessThanOrEqual(played.rounds);
    expect(played.resolved).toBeLessThanOrEqual(played.diagnosed);
    expect(empty).toMatchObject({
      rounds: 0,
      detection_median_ms: null,
      recovery_median_ms: null,
      blue_tokens_per_resolved_round: null,
    });
  });

  it("has one row per allowed kind of fault, adding up to the overall counts", () => {
    for (const matchup of results.matchups) {
      const sum = (count: (stats: DefenceStats) => number) =>
        matchup.by_fault.reduce((total, row) => total + count(row.stats), 0);

      expect(matchup.by_fault.map((row) => row.kind)).toEqual(
        matchup.tournament.config.faults,
      );
      expect(sum((stats) => stats.rounds)).toBe(matchup.overall.rounds);
      expect(sum((stats) => stats.resolved)).toBe(matchup.overall.resolved);
      expect(sum((stats) => stats.blue_tokens)).toBe(
        matchup.overall.blue_tokens,
      );
    }
  });

  it("counts finished rounds only", () => {
    for (const matchup of results.matchups) {
      const finished = matchup.rounds.filter(
        (summary) => summary.round.phase === "finished",
      );
      const { red, blue, none } = matchup.rounds_won;

      expect(matchup.rounds_finished).toBe(finished.length);
      expect(red + blue + none).toBe(finished.length);
      expect(matchup.overall.rounds).toBeLessThanOrEqual(finished.length);
    }
  });

  it("lets the UI derive the advantage from two matchups", () => {
    const [runbook, ai] = results.matchups;
    const rows = ai.by_fault.map((row, index) =>
      advantage(row.stats, runbook.by_fault[index].stats),
    );

    // One of one against one of two on `pod_kill`; nothing to compare on
    // the kinds one of the two never met.
    expect(rows).toEqual(["subject", null, null, null, null, null, null, null]);
    expect(advantage(ai.overall, runbook.overall)).toBe("tie");
    expect(advantage(runbook.overall, ai.overall)).toBe("tie");
  });

  it("leaves out the services Red never attacked", () => {
    expectTypeOf<AttackStats["attacks_by_target"]>().toEqualTypeOf<{
      gateway?: number;
      tasks?: number;
      notifier?: number;
    }>();
    expectTypeOf<
      AttackStats["favourite_target"]
    >().toEqualTypeOf<Service | null>();

    const [runbook, ai] = results.matchups;
    expect(runbook.red.attacks_by_target).toEqual({ gateway: 1, tasks: 1 });
    expect(ai.red.attacks_by_target).toEqual({ tasks: 1, notifier: 1 });
    expect(runbook.red.favourite_target).toBe("gateway");
    expect(runbook.red.ineffective_attacks).toBe(1);
  });
});

describe("usage", () => {
  const reports: UsageReport[] = samples.UsageReport;
  const addUp = (a: UsageTotals, b: UsageTotals): UsageTotals => ({
    calls: a.calls + b.calls,
    input_tokens: a.input_tokens + b.input_tokens,
    output_tokens: a.output_tokens + b.output_tokens,
    cache_creation_input_tokens:
      a.cache_creation_input_tokens + b.cache_creation_input_tokens,
    cache_read_input_tokens:
      a.cache_read_input_tokens + b.cache_read_input_tokens,
    total_tokens: a.total_tokens + b.total_tokens,
    duration_ms: a.duration_ms + b.duration_ms,
    cost_micro_usd: a.cost_micro_usd + b.cost_micro_usd,
  });

  it("sends the sum of the sides and the sum of the token counts", () => {
    const usages: UsageBySide[] = [
      ...samples.UsageBySide,
      ...reports.map((report) => report.totals),
    ];

    for (const usage of usages) {
      expect(usage.total).toEqual(addUp(usage.red, usage.blue));
      for (const totals of [usage.red, usage.blue, usage.total]) {
        expect(totals.total_tokens).toBe(
          totals.input_tokens +
            totals.output_tokens +
            totals.cache_creation_input_tokens +
            totals.cache_read_input_tokens,
        );
      }
    }
  });

  it("has a series that adds up to the totals of the period", () => {
    for (const report of reports) {
      const { points } = report.series;
      const red = points.reduce((sum, point) => sum + point.red_tokens, 0);
      const blue = points.reduce((sum, point) => sum + point.blue_tokens, 0);

      expect(red).toBe(report.totals.red.total_tokens);
      expect(blue).toBe(report.totals.blue.total_tokens);
      expect(points.length).toBeLessThanOrEqual(60);
    }
  });

  it("buckets the series by the period", () => {
    expect(reports.map((report) => report.period)).toEqual(samples.UsagePeriod);
    expect(reports.map((report) => report.series.bucket)).toEqual(
      samples.UsageBucket,
    );

    const [round, tournament, month] = reports.map((report) => report.series);
    expect(round.bucket_ms).toBe(10_000);
    expect(round.points.every((point) => point.round_number === null)).toBe(
      true,
    );
    expect(tournament.bucket_ms).toBeNull();
    expect(tournament.points.map((point) => point.round_number)).toEqual([
      1, 2, 3,
    ]);
    expect(month.points.map((point) => point.start)).toEqual([
      "2026-12-01T00:00:00Z",
    ]);
  });

  it("gives the Live card the three periods in one report", () => {
    const [round, tournament, empty] = reports;

    expect(round.overview.round).toEqual(round.totals.total);
    expect(round.overview.tournament).toEqual(tournament.totals.total);
    expect(round.overview).toEqual(tournament.overview);
    expect(round.budget).toEqual(tournament.budget);
    expect(empty.overview).toMatchObject({ round: null, tournament: null });
    expect(empty.tournament).toBeNull();
    expect(empty.rounds).toEqual([]);
  });

  it("marks what the live stream still has to add", () => {
    expectTypeOf<UsageReport["last_seq"]>().toEqualTypeOf<number | null>();

    const [round, , empty] = reports;
    expect(empty.last_seq).toBeNull();
    for (const call of round.recent_calls) {
      expect(call.seq).toBeLessThanOrEqual(round.last_seq ?? -1);
    }
    const seqs = round.recent_calls.map((call) => call.seq);
    expect(seqs).toEqual([...seqs].sort((a, b) => b - a));
  });

  it("has a budget without an amount until the referee is told one", () => {
    expectTypeOf<CreditBudget["included_micro_usd"]>().toEqualTypeOf<
      number | null
    >();
    expectTypeOf<CreditBudget["projected_micro_usd"]>().toEqualTypeOf<
      number | null
    >();
    expectTypeOf<CreditBudget["period_end"]>().toEqualTypeOf<string>();

    const [known, unknown] = samples.CreditBudget;
    expect(known.included_micro_usd).toBe(100_000_000);
    expect(known.projected_micro_usd).toBeGreaterThan(known.used_micro_usd);
    expect(unknown).toHaveProperty("included_micro_usd", null);
  });

  it("has a prepaid balance next to the month when the referee is told one", () => {
    expectTypeOf<
      CreditBudget["balance"]
    >().toEqualTypeOf<CreditBalance | null>();
    expectTypeOf<CreditBalance["since"]>().toEqualTypeOf<string>();
    expectTypeOf<CreditBalance["left_micro_usd"]>().toEqualTypeOf<number>();
    expectTypeOf<CreditBalance["rounds_left"]>().toEqualTypeOf<number | null>();

    const [month, , prepaid] = samples.CreditBudget;
    expect(month.balance).toBeNull();
    // The month goes on next to the balance, without an allowance.
    expect(prepaid.included_micro_usd).toBeNull();
    expect(prepaid.period_start).toBe("2026-12-01T00:00:00Z");
    const balance = prepaid.balance;
    expect(balance).not.toBeNull();
    if (balance !== null) {
      expect(balance.left_micro_usd).toBe(
        balance.amount_micro_usd - balance.used_micro_usd,
      );
      expect(balance.rounds_left).not.toBeNull();
    }
    const [, fresh] = samples.CreditBalance;
    expect(fresh.rounds_finished).toBe(0);
    expect(fresh.used_per_round_micro_usd).toBeNull();
    expect(fresh.rounds_left).toBeNull();
  });

  it("builds the query string from a query", () => {
    const toSearch = (query: UsageQuery) =>
      new URLSearchParams(
        Object.entries(query).filter(
          (entry): entry is [string, string] => entry[1] !== null,
        ),
      ).toString();

    expectTypeOf<UsageQuery["period"]>().toEqualTypeOf<UsagePeriod>();
    expectTypeOf<UsageQuery["round_id"]>().toEqualTypeOf<string | null>();
    expect(samples.UsageQuery.map(toSearch)).toEqual([
      "period=month",
      "period=round&round_id=0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
      "period=tournament&tournament_id=0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
    ]);
  });
});

describe("read API scalars", () => {
  it("reads every integer as a number that is exact", () => {
    expectTypeOf<UsageTotals["total_tokens"]>().toEqualTypeOf<number>();
    expectTypeOf<UsageTotals["cost_micro_usd"]>().toEqualTypeOf<number>();
    expectTypeOf<CreditBudget["used_micro_usd"]>().toEqualTypeOf<number>();
    expectTypeOf<RoundStep["offset_ms"]>().toEqualTypeOf<number>();
    expectTypeOf<RoundSummary["detection_ms"]>().toEqualTypeOf<number | null>();

    const numbers = [
      samples.ModelCatalogue,
      samples.TournamentResults,
      samples.RoundLog,
      samples.UsageReport,
    ].flatMap(numbersIn);

    expect(numbers.length).toBeGreaterThan(500);
    for (const value of numbers) {
      expect(Number.isSafeInteger(value)).toBe(true);
    }
  });

  it("has exactly the enum values the Rust side writes", () => {
    expectTypeOf<
      (typeof samples.Connection)[number]
    >().toEqualTypeOf<Connection>();
    expectTypeOf<
      (typeof samples.ModelSpeed)[number]
    >().toEqualTypeOf<ModelSpeed>();
    expectTypeOf<
      (typeof samples.TournamentStatus)[number]
    >().toEqualTypeOf<TournamentStatus>();
    expectTypeOf<
      (typeof samples.RoundOutcome)[number]
    >().toEqualTypeOf<RoundOutcome>();
    expectTypeOf<(typeof samples.Actor)[number]>().toEqualTypeOf<Actor>();
    expectTypeOf<
      (typeof samples.UsagePeriod)[number]
    >().toEqualTypeOf<UsagePeriod>();
    expectTypeOf<
      (typeof samples.UsageBucket)[number]
    >().toEqualTypeOf<UsageBucket>();

    expect(samples.Connection).toEqual([
      "api_credits",
      "claude_code_session",
      "local_ollama",
    ]);
    expect(samples.TournamentStatus).toEqual([
      "running",
      "finished",
      "stopped",
    ]);
    expect(samples.RoundOutcome).toHaveLength(7);
    expect(samples.RoundOutcome).toContain("parried");
    expect(samples.RoundOutcome).toContain("stopped");
    expect(samples.Actor).toEqual(["red", "blue", "referee"]);
  });
});

describe("errors", () => {
  it("accept any string as a code and still compare with the known ones", () => {
    expectTypeOf<ErrorCode>().toEqualTypeOf<string>();
    expectTypeOf<ErrorBody["error"]>().toEqualTypeOf<{
      code: ErrorCode;
      message: string;
    }>();

    const body = parse<ErrorBody>(
      '{"error":{"code":"tournament_running","message":"a tournament is running"}}',
    );
    const isConflict = (error: ErrorBody) =>
      error.error.code === "tournament_running" ||
      error.error.code === "series_full";

    expect(isConflict(body)).toBe(true);
    expect(samples.ErrorBody.map(isConflict)).toEqual([false, true]);
    expect(samples.ErrorCode).toContain("invalid_config");
    expect(samples.ErrorCode).toContain("tournament_paused");
  });
});
