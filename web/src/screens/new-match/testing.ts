// Model catalogues for the tests of the New match screen. Not part of the app.
import { samples } from "../../types/generated/samples.ts";
import type {
  Connection,
  ModelCatalogue,
  TournamentConfig,
} from "../../types/index.ts";

/**
 * The sample catalogue of the contract, written by the Rust serializer, as a
 * response arrives (parsed JSON of the declared type): the four Claude
 * models on the API credits and the Claude Code session, the local model
 * (`llama3.3`) on Ollama, Ollama not available, Sonnet against Opus on the
 * API credits by default, and estimates for everything but the local model.
 */
export function sampleCatalogue(): ModelCatalogue {
  return JSON.parse(
    JSON.stringify(samples.ModelCatalogue[0]),
  ) as ModelCatalogue;
}

/**
 * The sample catalogue with some connections made available or not, and
 * its default configuration changed by `defaults`.
 */
export function catalogueWith({
  available = {},
  defaults = {},
}: {
  available?: Partial<Record<Connection, boolean>>;
  defaults?: Partial<TournamentConfig>;
} = {}): ModelCatalogue {
  const catalogue = sampleCatalogue();
  return {
    ...catalogue,
    connections: catalogue.connections.map((info) => ({
      ...info,
      available: available[info.connection] ?? info.available,
    })),
    default_config: { ...catalogue.default_config, ...defaults },
  };
}
