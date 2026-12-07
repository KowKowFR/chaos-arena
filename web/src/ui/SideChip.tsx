import type { Side } from "../types/index.ts";
import { classNames } from "./classNames.ts";
import styles from "./SideChip.module.css";

interface SideChipProps {
  side: Side;
  className?: string;
}

/**
 * Side chip (design/DESIGN.md §4): the small colored square shown next to
 * the name of a side. Decorative: the name next to it carries the meaning.
 */
export function SideChip({ side, className }: SideChipProps) {
  return (
    <span
      className={classNames(styles.chip, styles[side], className)}
      aria-hidden="true"
    />
  );
}
