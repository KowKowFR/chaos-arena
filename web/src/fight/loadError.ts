/** Whether `error` is a chunk that did not download (often after a deploy). */
export function isLoadError(error: unknown): boolean {
  const text = error instanceof Error ? `${error.name} ${error.message}` : "";
  return /dynamically imported module|Importing a module script failed|ChunkLoadError|Failed to fetch/i.test(
    text,
  );
}
