// The top-level shape of every response of the read API (see `shape.ts` for
// what is checked and why). Each one is typed by its generated binding: when
// the Rust type changes, the compiler says which line to change here.
import type {
  ErrorDetail,
  ModelCatalogue,
  RoundLog,
  Tournament,
  TournamentResults,
  UsageReport,
} from "../types/index.ts";
import type { ResponseShape } from "./shape.ts";

export const modelCatalogueShape: ResponseShape<ModelCatalogue> = {
  name: "ModelCatalogue",
  fields: {
    models: "array",
    connections: "array",
    default_config: "object",
    round_duration_estimate_ms: "number|null",
  },
};

export const tournamentShape: ResponseShape<Tournament> = {
  name: "Tournament",
  fields: {
    id: "string",
    config: "object",
    status: "string",
    created_at: "string",
    ended_at: "string|null",
    stop_reason: "string|null",
  },
};

export const tournamentResultsShape: ResponseShape<TournamentResults> = {
  name: "TournamentResults",
  fields: {
    tournament_id: "string",
    matchups: "array",
  },
};

export const roundLogShape: ResponseShape<RoundLog> = {
  name: "RoundLog",
  fields: {
    summary: "object",
    max_round_duration_ms: "number",
    steps: "array",
    markers: "array",
    analysis: "string|null",
  },
};

export const usageReportShape: ResponseShape<UsageReport> = {
  name: "UsageReport",
  fields: {
    period: "string",
    generated_at: "string",
    last_seq: "number|null",
    tournament: "object|null",
    tournament_count: "number",
    round_count: "number",
    totals: "object",
    overview: "object",
    blue_tokens_per_resolved_round: "number|null",
    series: "object",
    by_model: "array",
    blue_efficiency: "array",
    budget: "object",
    recent_calls: "array",
    rounds: "array",
  },
};

/** The content of the referee's error body (`{ "error": { ... } }`). */
export const errorDetailShape: ResponseShape<ErrorDetail> = {
  name: "ErrorDetail",
  fields: {
    code: "string",
    message: "string",
  },
};
