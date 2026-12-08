/**
 * Plays the sample round (`sampleRound.ts`) into the live store, in real
 * time and round after round, as if the referee were streaming it. This is
 * what `/live?demo=1` shows; nothing calls it otherwise.
 */
import { ingest, type LiveEvent, type LiveStore } from "../../../live/index.ts";
// The store is emptied before and after the sample match, so that sample
// rounds and rounds of the referee never sit side by side.
import { emptyLiveData } from "../../../live/state.ts";
import type { Score, Side } from "../../../types/index.ts";
import {
  SAMPLE_ROUND_MS,
  sampleRound,
  samplePastRound,
  type Scripted,
} from "./sampleRound.ts";

/** Number of the first sample round played: the "Round 07" of the mockup. */
export const FIRST_SAMPLE_ROUND = 7;

/** Total of the tournament when the first sample round opens, as the mockup. */
export const SAMPLE_TOTAL: Score = { red: 412, blue: 538 };

/** Winners of the three rounds before it, oldest first. */
const PAST_WINNERS: readonly Side[] = ["blue", "red", "blue"];

/** Time between the end of a sample round and the next one. */
export const SAMPLE_PAUSE_MS = 20_000;

/**
 * Starts the sample match in `store` and returns the function that stops it.
 * Both empty the store.
 */
export function playSampleMatch(store: LiveStore): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;
  let number = FIRST_SAMPLE_ROUND;
  let total = SAMPLE_TOTAL;
  const queue: Scripted[] = [];

  function queueRound(startMs: number): void {
    const round = sampleRound(number, startMs, total);
    queue.push(...round.events);
    total = round.after;
    number += 1;
  }

  function step(): void {
    const now = Date.now();
    const due: LiveEvent[] = [];
    while (queue.length > 0 && queue[0].atMs <= now) {
      const { atMs, roundId, payload } = queue.shift() as Scripted;
      seq += 1;
      due.push({
        seq,
        at: new Date(atMs).toISOString(),
        round_id: roundId,
        ...payload,
      });
    }
    ingest(store, due);
    if (queue.length === 0) {
      queueRound(now + SAMPLE_PAUSE_MS);
    }
    timer = setTimeout(step, Math.max(0, queue[0].atMs - Date.now()));
  }

  const startMs = Date.now();
  store.setState(emptyLiveData());
  PAST_WINNERS.forEach((winner, index) => {
    const roundsAgo = PAST_WINNERS.length - index;
    queue.push(
      samplePastRound(
        FIRST_SAMPLE_ROUND - roundsAgo,
        winner,
        startMs - roundsAgo * (SAMPLE_ROUND_MS + SAMPLE_PAUSE_MS),
      ),
    );
  });
  queueRound(startMs);
  step();

  return () => {
    clearTimeout(timer);
    store.setState(emptyLiveData());
  };
}
