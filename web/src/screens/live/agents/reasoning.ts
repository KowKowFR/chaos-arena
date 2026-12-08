/**
 * The reasoning of one side as the terminal of its card shows it: the lines
 * received so far and how far the typing got.
 *
 * The store holds the reasoning as one growing string. This module turns it
 * into lines as it arrives: {@link receive} folds only what was added and
 * {@link tick} moves a cursor. A delta costs its own characters plus a copy
 * of the list of lines (at most {@link MAX_LINES} references); what was
 * received before it is not read again, however long the reasoning is.
 * Everything here is pure; `reasoningFeed.ts` is what makes it tick.
 *
 * # Lines
 *
 * A line is what the side wrote between two line breaks. Blank lines are
 * skipped. A line longer than {@link MAX_LINE_CHARS} continues on the next
 * one, and only the last {@link MAX_LINES} lines are kept, so the cost of
 * showing the reasoning does not depend on how much of it there is.
 *
 * # Typing
 *
 * What is received is not shown at once: the cursor moves through it a few
 * characters per tick (design/DESIGN.md §5). It never falls behind the
 * stream: when text arrives, the pace is raised so that everything received
 * is on screen within {@link LAG_TICKS} ticks, and it is not lowered again
 * before the cursor has caught up. With a tick every {@link TICK_MS}, a
 * character is on screen at most {@link MAX_LAG_MS} after it reached the
 * store.
 */

/** Lines kept. Older ones are dropped, oldest first. */
export const MAX_LINES = 200;

/** Longest line. What a longer one holds beyond that goes to the next line. */
export const MAX_LINE_CHARS = 2000;

/** Time between two steps of the cursor: 10 Hz, the ceiling of §5. */
export const TICK_MS = 100;

/** Characters typed per tick when nothing presses (§5: 2 to 5). */
export const MIN_STEP = 3;

/** The longest a received character waits before it is on screen. */
export const MAX_LAG_MS = 1000;

/** Ticks within which what is received is typed, the first one included. */
export const LAG_TICKS = MAX_LAG_MS / TICK_MS;

/** Characters of the end of the previous text used to find it in the next. */
const PROBE_CHARS = 64;

/** Places where the probe is looked for before giving up. */
const MAX_PROBES = 8;

export type ReasoningLine = {
  /** Stable for the life of the line; increasing in the order of the text. */
  id: number;
  text: string;
  /**
   * Whether the line is complete: its line break was received, or it reached
   * {@link MAX_LINE_CHARS}. An open line can still grow.
   */
  closed: boolean;
};

export type Reasoning = {
  /** The text of the store this was built from. */
  source: string;
  /** The lines received, oldest first, the ones not typed yet included. */
  lines: readonly ReasoningLine[];
  /** Whether older lines were dropped to keep {@link MAX_LINES}. */
  dropped: boolean;
  /** Index in `lines` of the line being typed. The ones before it are done. */
  cursor: number;
  /** Characters of the line being typed that are on screen. */
  chars: number;
  /** Characters received that are not on screen yet. */
  pending: number;
  /** Characters typed per tick. `0` when nothing is pending. */
  step: number;
  /** Whitespace received after a line break, kept for the line it indents. */
  lead: string;
  /** `id` of the next line. */
  nextId: number;
};

const EMPTY: Reasoning = {
  source: "",
  lines: [],
  dropped: false,
  cursor: 0,
  chars: 0,
  pending: 0,
  step: 0,
  lead: "",
  nextId: 0,
};

function isHighSurrogate(code: number): boolean {
  return code >= 0xd800 && code <= 0xdbff;
}

/**
 * The first `length` characters of `text`, one more when that would cut a
 * surrogate pair in two.
 */
export function sliceWhole(text: string, length: number): string {
  const cut =
    length > 0 &&
    length < text.length &&
    isHighSurrogate(text.charCodeAt(length - 1));
  return text.slice(0, cut ? length + 1 : length);
}

/**
 * How many characters at the start of `next` were already at the end of
 * `previous`, or `-1` when `next` does not continue `previous`.
 *
 * The store only appends: the last characters of `previous` are then found
 * where they were, which is checked without reading the rest of the text.
 * The store also drops the oldest half of a text that grew too long: `next`
 * then starts in the middle of `previous`, and the place is found from the
 * last characters of `previous`.
 */
export function overlap(previous: string, next: string): number {
  const probe = previous.slice(-PROBE_CHARS);
  if (
    next.length >= previous.length &&
    next.startsWith(probe, previous.length - probe.length)
  ) {
    return previous.length;
  }
  let at = next.lastIndexOf(probe);
  for (let tries = 0; at !== -1 && tries < MAX_PROBES; tries += 1) {
    const length = at + probe.length;
    if (previous.endsWith(next.slice(0, length))) {
      return length;
    }
    at = at === 0 ? -1 : next.lastIndexOf(probe, at - 1);
  }
  return -1;
}

/** `state` with everything received on screen. */
export function revealAll(state: Reasoning): Reasoning {
  if (state.pending === 0) {
    return state;
  }
  const cursor = state.lines.length - 1;
  return {
    ...state,
    cursor,
    chars: state.lines[cursor].text.length,
    pending: 0,
    step: 0,
  };
}

/** `state` with `delta` appended to what was received. */
function fold(state: Reasoning, delta: string): Reasoning {
  const lines = state.lines.slice();
  let { cursor, chars, pending, lead, nextId, dropped } = state;

  const closeLast = () => {
    const last = lines.at(-1);
    if (last !== undefined && !last.closed) {
      lines[lines.length - 1] = { ...last, closed: true };
    }
  };

  const append = (text: string) => {
    let rest = text;
    while (rest !== "") {
      let open = lines.at(-1);
      if (open === undefined || open.closed) {
        open = { id: nextId, text: "", closed: false };
        nextId += 1;
        lines.push(open);
      }
      let room = MAX_LINE_CHARS - open.text.length;
      if (room < rest.length && isHighSurrogate(rest.charCodeAt(room - 1))) {
        room += 1;
      }
      const piece = rest.slice(0, room);
      rest = rest.slice(room);
      const grown = open.text + piece;
      lines[lines.length - 1] = {
        ...open,
        text: grown,
        closed: grown.length >= MAX_LINE_CHARS,
      };
      pending += piece.length;
    }
  };

  delta
    .replaceAll("\r", "")
    .split("\n")
    .forEach((part, index) => {
      if (index > 0) {
        closeLast();
        lead = "";
      }
      if (part === "") {
        return;
      }
      const last = lines.at(-1);
      if (last !== undefined && !last.closed) {
        append(part);
      } else if (part.trim() === "") {
        // Between two lines: an indentation whose line has not started, or
        // the spaces of a blank line.
        lead = (lead + part).slice(-MAX_LINE_CHARS);
      } else {
        append(lead + part);
        lead = "";
      }
    });

  const excess = lines.length - MAX_LINES;
  if (excess > 0) {
    // What is dropped before it was typed is no longer waiting.
    for (let index = cursor; index < excess; index += 1) {
      pending -= lines[index].text.length - (index === cursor ? chars : 0);
    }
    lines.splice(0, excess);
    dropped = true;
    if (cursor < excess) {
      cursor = 0;
      chars = 0;
    } else {
      cursor -= excess;
    }
  }

  return { ...state, lines, dropped, cursor, chars, pending, lead, nextId };
}

/** The reasoning for `text`, all of it on screen: nothing is typed again. */
export function start(text: string): Reasoning {
  return revealAll({ ...fold(EMPTY, text), source: text });
}

/**
 * `state` after the store's text became `text`: the lines it adds are
 * received, and wait for {@link tick} to be typed.
 */
export function receive(state: Reasoning, text: string): Reasoning {
  if (text === state.source) {
    return state;
  }
  const kept = overlap(state.source, text);
  if (kept === -1) {
    // Another text altogether: the store started the round again.
    return start(text);
  }
  const folded = fold(state, text.slice(kept));
  if (folded.pending === 0) {
    return { ...folded, source: text, step: 0 };
  }
  return {
    ...folded,
    source: text,
    step: Math.max(
      state.pending > 0 ? state.step : 0,
      MIN_STEP,
      Math.ceil(folded.pending / LAG_TICKS),
    ),
  };
}

/** `state` one tick later: the cursor moved `step` characters further. */
export function tick(state: Reasoning): Reasoning {
  if (state.pending === 0) {
    return state;
  }
  const typed = Math.min(state.step, state.pending);
  let { cursor, chars } = state;
  let left = typed;
  while (left > 0) {
    const room = state.lines[cursor].text.length - chars;
    if (room >= left) {
      chars += left;
      left = 0;
    } else {
      // The line is done: go on with the next one.
      left -= room;
      cursor += 1;
      chars = 0;
    }
  }
  const pending = state.pending - typed;
  return {
    ...state,
    cursor,
    chars,
    pending,
    step: pending === 0 ? 0 : state.step,
  };
}
