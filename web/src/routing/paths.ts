/**
 * Public URL of every screen. This is the contract between screens: link to
 * another screen through this module, never with a string literal.
 *
 * | Path                      | Screen    | Layout         |
 * | ------------------------- | --------- | -------------- |
 * | `/`                       | Home      | top navigation |
 * | `/brand`                  | Brand     | top navigation |
 * | `/new-match`              | New match | sidebar        |
 * | `/live`                   | Live      | sidebar        |
 * | `/results/:tournamentId?` | Results   | sidebar        |
 * | `/replay/:roundId?`       | Replay    | sidebar        |
 * | `/usage`                  | Usage     | sidebar        |
 * | `/attacks`                | Attacks   | sidebar        |
 * | `/glossary`               | Glossary  | sidebar        |
 * | anything else             | Not found | top navigation |
 *
 * Results and Replay take an optional id. Without it (the sidebar links),
 * the screen picks what to show; read the id with `useParams`.
 */
export const paths = {
  home: "/",
  brand: "/brand",
  newMatch: "/new-match",
  live: "/live",
  results: "/results",
  replay: "/replay",
  usage: "/usage",
  attacks: "/attacks",
  glossary: "/glossary",
} as const;

/** Names of the URL parameters, as the screens read them with `useParams`. */
export type ResultsParams = { tournamentId?: string };
export type ReplayParams = { roundId?: string };

/** Results of one tournament. */
export function resultsPath(tournamentId: string): string {
  return `${paths.results}/${encodeURIComponent(tournamentId)}`;
}

/** Replay of one round. */
export function replayPath(roundId: string): string {
  return `${paths.replay}/${encodeURIComponent(roundId)}`;
}
