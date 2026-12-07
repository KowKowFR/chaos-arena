import { useEffect, useState } from "react";

export interface TypedTextOptions {
  /** Characters revealed at each tick (design: 2 to 5). */
  charsPerTick?: number;
  /** Time between two ticks, in ms (design: 100 to 200). */
  tickMs?: number;
  /** False pauses the typing where it is (off-screen, hidden tab). */
  running?: boolean;
  /** True shows the whole text at once (reduced motion). */
  instant?: boolean;
}

/**
 * Typing animation (design/DESIGN.md §5): returns the part of `text`
 * revealed so far, `charsPerTick` more characters every `tickMs`. Starts
 * over when `text` changes. The timer stops as soon as the text is complete.
 */
export function useTypedText(
  text: string,
  {
    charsPerTick = 2,
    tickMs = 100,
    running = true,
    instant = false,
  }: TypedTextOptions = {},
): string {
  const [progress, setProgress] = useState({ text, chars: 0 });
  if (progress.text !== text) {
    // A new text: start typing again from its first character.
    setProgress({ text, chars: 0 });
  }
  const chars = progress.text === text ? progress.chars : 0;
  const complete = instant || chars >= text.length;

  useEffect(() => {
    if (complete || !running) {
      return;
    }
    const timer = window.setInterval(() => {
      setProgress((current) =>
        current.text === text
          ? { text, chars: current.chars + charsPerTick }
          : current,
      );
    }, tickMs);
    return () => window.clearInterval(timer);
  }, [complete, running, text, charsPerTick, tickMs]);

  return complete ? text : text.slice(0, chars);
}
