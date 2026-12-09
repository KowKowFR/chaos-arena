/**
 * The sample round of the Live screen: the scenario of the mockup
 * (design/reference/03-live.dc.html) written as the events the referee
 * would stream, so that every block of the screen can be reviewed without a
 * referee. SAMPLE DATA: nothing here was measured or produced by a model.
 * The agents write for the spectators in French, as the prompts ask
 * (`red-v3`, `blue-v2`); tool names, arguments and results stay as the
 * system spells them.
 *
 * Timeline, in seconds: calm, Red attacks at 3, the fault is active at 8,
 * Blue declares a partial diagnosis at 30 and the correct one at 56, the
 * SLOs are back to green and the round is over at 80.
 */
import type {
  Diagnosis,
  DiagnosisOutcome,
  EventPayload,
  Round,
  RoundId,
  Score,
  Side,
} from "../../../types/index.ts";

export const SAMPLE_TOURNAMENT = "sample-tournament";
export const RED_MODEL = "claude-sonnet-5-5";
export const BLUE_MODEL = "claude-opus-5-5";

/** Length of the sample round. */
export const SAMPLE_ROUND_MS = 80_000;

/** One event of the script: when it happens, in which round, and what. */
export type Scripted = {
  atMs: number;
  roundId: RoundId;
  payload: EventPayload;
};

export function sampleRoundId(number: number): RoundId {
  return `sample-round-${String(number).padStart(2, "0")}`;
}

function iso(ms: number): string {
  return new Date(ms).toISOString();
}

/** p95 of the gateway `second` seconds into the round, as in the mockup. */
function latencyMs(second: number): number {
  const s = second - 3;
  if (s < 5) {
    return 120 + (((s % 3) + 3) % 3) * 4;
  }
  if (s < 14) {
    return 120 + (s - 5) * 58;
  }
  if (s < 62) {
    return 640 + ((s * 7) % 5) * 10;
  }
  if (s < 76) {
    return 640 - (s - 62) * 37;
  }
  return 118 + (s % 3) * 5;
}

/**
 * A round that ended before the sample round, as the one `round.finished`
 * event a spectator who joined late would have of it.
 */
export function samplePastRound(
  number: number,
  winner: Side,
  finishedMs: number,
): Scripted {
  const id = sampleRoundId(number);
  const data: Round = {
    id,
    tournament_id: SAMPLE_TOURNAMENT,
    number,
    phase: "finished",
    score: winner === "blue" ? { red: 10, blue: 90 } : { red: 80, blue: 20 },
    winner,
    opened_at: iso(finishedMs - SAMPLE_ROUND_MS),
    finished_at: iso(finishedMs),
  };
  return {
    atMs: finishedMs,
    roundId: id,
    payload: { type: "round.finished", data },
  };
}

/**
 * The events of sample round `number`, opened at `startMs`, oldest first.
 * `before` is the total of the tournament when it opens.
 */
export function sampleRound(
  number: number,
  startMs: number,
  before: Score,
): { events: Scripted[]; after: Score } {
  const roundId = sampleRoundId(number);
  const events: Scripted[] = [];
  const at = (second: number, payload: EventPayload) => {
    events.push({ atMs: startMs + second * 1000, roundId, payload });
  };

  const round: Round = {
    id: roundId,
    tournament_id: SAMPLE_TOURNAMENT,
    number,
    phase: "open",
    score: { red: 0, blue: 0 },
    winner: null,
    opened_at: iso(startMs),
    finished_at: null,
  };
  const points: Score = { red: 0, blue: 0 };
  const total: Score = { ...before };

  const say = (second: number, side: Side, text: string) =>
    at(second, { type: "agent.text", data: { side, text: `${text}\n` } });
  const usage = (second: number, side: Side, input: number, output: number) =>
    at(second, {
      type: "llm.usage",
      data: {
        round_id: roundId,
        side,
        model: side === "red" ? RED_MODEL : BLUE_MODEL,
        input_tokens: input,
        output_tokens: output,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: Math.round(input / 2),
        duration_ms: 2400,
        cost_micro_usd: Math.round(input * 3 + output * 15),
      },
    });
  const score = (second: number, side: Side, gained: number) => {
    points[side] += gained;
    total[side] += gained;
    at(second, {
      type: "score.updated",
      data: { round: { ...points }, tournament: { ...total } },
    });
  };
  const search = (
    second: number,
    tool: string,
    args: Record<string, string | number>,
    output: string,
    side: Side = "blue",
  ) => {
    const id = `${roundId}-${side}-call-${second}`;
    at(second, {
      type: "tool.call",
      data: { id, side, tool, args, verdict: { status: "allowed" } },
    });
    at(second + 1, {
      type: "tool.result",
      data: { call_id: id, output, is_error: false, diagnosis: null },
    });
  };
  const refused = (
    second: number,
    tool: string,
    args: Record<string, string | number>,
    message: string,
  ) => {
    at(second, {
      type: "tool.call",
      data: {
        id: `${roundId}-call-${second}-refused`,
        side: "blue",
        tool,
        args,
        verdict: { status: "refused", reason: "out_of_bounds", message },
      },
    });
  };
  const declare = (
    second: number,
    diagnosis: Diagnosis,
    outcome: DiagnosisOutcome,
    attempt: number,
    output: string,
  ) => {
    const id = `${roundId}-call-${second}`;
    at(second, {
      type: "tool.call",
      data: {
        id,
        side: "blue",
        tool: "declare",
        args: diagnosis,
        verdict: { status: "allowed" },
      },
    });
    at(second, {
      type: "tool.result",
      data: {
        call_id: id,
        output,
        is_error: false,
        diagnosis: { diagnosis, outcome, attempt, attempts_left: 3 - attempt },
      },
    });
  };

  // Calm.
  at(0, { type: "round.opened", data: round });
  at(0, {
    type: "score.updated",
    data: { round: { ...points }, tournament: { ...total } },
  });
  say(0, "red", "Je relis l'historique : Blue a raté 2 pannes réseau sur 6.");
  say(0, "blue", "Tout est vert. Je surveille le p95 et les erreurs.");
  usage(1, "blue", 2100, 140);

  // Red's turn: it looks at the cluster, then attacks. Its steps are
  // shown as "observing" until the round is over.
  at(3, { type: "round.phase", data: { phase: "attack" } });
  usage(3, "red", 3200, 180);
  say(3, "red", "De quel service tout dépend-il ? Je regarde les pods.");
  search(4, "pods", {}, "5/5 Running · tasks 2 replicas", "red");
  say(
    5,
    "red",
    "tasks appelle notifier à chaque requête : tasks lent, tout est lent.",
  );
  search(
    5,
    "promql",
    {
      query:
        "histogram_quantile(0.95, sum by (le, service) (rate(http_duration_bucket[1m])))",
    },
    "gateway 118 ms · tasks 98 ms · notifier 31 ms",
    "red",
  );
  usage(6, "red", 3900, 210);
  say(6, "red", "Choix fait : 600 ms sur tasks, Blue rate les pannes réseau.");
  at(8, {
    type: "red.attack",
    data: {
      kind: "network_latency",
      target: "tasks",
      intensity: 600,
      justification: "Blue a raté deux pannes réseau sur six.",
    },
  });
  at(8, { type: "round.phase", data: { phase: "in_progress" } });

  // Detection: Blue only observes.
  say(12, "red", "Impact visible : le p95 dépasse 600 ms. J'observe.");
  usage(12, "blue", 3900, 210);
  say(12, "blue", "Le p95 dépasse 300 ms. Quel service ralentit ?");
  search(
    13,
    "promql",
    {
      query:
        "histogram_quantile(0.95, sum by (le, service) (rate(http_duration_bucket[30s])))",
    },
    "gateway 660 ms · tasks 640 ms · notifier 31 ms",
  );
  score(13, "blue", 20);
  say(17, "blue", "Quelque chose plante ? Je regarde les pods.");
  search(18, "pods", {}, "5/5 Running · no restart");
  usage(24, "blue", 4300, 190);
  say(
    25,
    "blue",
    "Aucun redémarrage : ni plantage ni manque de mémoire. Logs de tasks.",
  );
  search(
    26,
    "logs",
    { service: "tasks", lines: 50 },
    "WARN timeout 2000 ms calling notifier (x14)",
  );
  usage(28, "blue", 5200, 260);
  say(29, "blue", "tasks attend notifier. Est-ce notifier qui est touché ?");

  // Repair: from Blue's first declaration.
  declare(
    30,
    { service: "notifier", kind: "network_latency" },
    "partial",
    1,
    "partial: one of the two is right",
  );
  score(30, "red", 5);
  say(33, "blue", "Partiel. Un événement sur le cluster ?");
  search(34, "events", {}, "no abnormal event");
  say(36, "blue", "Plus de réplicas de tasks absorberaient le délai.");
  refused(
    36,
    "scale",
    { service: "tasks", replicas: 40 },
    "replicas must be between 1 and 5",
  );
  say(41, "blue", "notifier est-il lent, ou est-ce le réseau vers lui ?");
  search(
    42,
    "promql",
    { query: 'rate(http_errors_total{service="notifier"}[30s])' },
    "0.2 % errors · slow responses",
  );
  usage(44, "blue", 7400, 330);
  say(
    45,
    "blue",
    "notifier répond à sa vitesse habituelle : le délai est sur tasks.",
  );
  declare(
    56,
    { service: "tasks", kind: "network_latency" },
    "correct",
    2,
    "correct: right service, right kind",
  );

  // Back to green.
  at(56, { type: "round.phase", data: { phase: "recovering" } });
  score(56, "blue", 40);
  say(56, "red", "Blue l'a trouvé. Je prépare la manche suivante.");
  say(
    56,
    "blue",
    "Diagnostic déposé. J'attends que les SLO repassent au vert.",
  );
  usage(57, "red", 4100, 120);

  // Reveal.
  say(79, "blue", "Vert assez longtemps. Post-mortem enregistré.");
  score(80, "blue", 30);
  at(80, {
    type: "round.finished",
    data: {
      ...round,
      phase: "finished",
      score: { ...points },
      winner: "blue",
      finished_at: iso(startMs + SAMPLE_ROUND_MS),
    },
  });

  // The SLO series, read every 2 s.
  for (let second = 0; second < 80; second += 2) {
    const p95 = latencyMs(second);
    at(second, {
      type: "slo.sample",
      data: {
        gateway_error_rate: 0.002,
        gateway_latency_p95_ms: p95,
        service_latency_p95_ms: {
          gateway: p95,
          tasks: p95 > 300 ? p95 - 20 : 98,
          notifier: 31,
        },
      },
    });
  }

  // Stable: events of the same instant keep the order they were written in,
  // except the end of the round, which nothing follows.
  const isEnd = (event: Scripted) => event.payload.type === "round.finished";
  events.sort((a, b) => a.atMs - b.atMs || Number(isEnd(a)) - Number(isEnd(b)));
  return { events, after: total };
}
