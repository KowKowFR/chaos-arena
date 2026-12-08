import blocks from "./blocks.module.css";
import type { ModelNames } from "./models.ts";

interface ModelNameProps {
  /** The model as the usage records name it. */
  id: string;
  names: ModelNames;
}

/**
 * The name of a model from the catalogue, or its identifier in Geist Mono
 * when the catalogue does not list it (a local model, a newer model, or the
 * catalogue not loaded): an unknown model is still shown.
 */
export function ModelName({ id, names }: ModelNameProps) {
  const name = names.get(id);
  return name === undefined ? (
    <span className={blocks.modelId}>{id}</span>
  ) : (
    name
  );
}
