import { AnimatedText } from "./AnimatedText.tsx";
import { useCountUp, type CountUpOptions } from "./useCountUp.ts";

interface CountUpProps extends CountUpOptions {
  /** The number to reach. Changing it counts again from zero. */
  value: number;
  /** Turns the running value into text. Rounds to an integer by default. */
  format?: (value: number) => string;
  className?: string;
}

const toInteger = (value: number) => String(Math.round(value));

/**
 * A number that counts up from zero (design/DESIGN.md §5). Assistive
 * technology reads the final value only. Add the `tabular-nums` class so
 * the digits keep their width while they change.
 */
export function CountUp({
  value,
  format = toInteger,
  className,
  ...options
}: CountUpProps) {
  const current = useCountUp(value, options);

  return (
    <AnimatedText label={format(value)} className={className}>
      {format(current)}
    </AnimatedText>
  );
}
