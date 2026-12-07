import { useId, type ReactNode } from "react";
import { messages } from "../../i18n/index.ts";
import { Card } from "../../ui/Card.tsx";
import styles from "./BlockPlaceholder.module.css";

interface BlockPlaceholderProps {
  /** Title of the block, as the finished block will show it. */
  title: ReactNode;
  /** What already works in the block, shown at the right of its title. */
  aside?: ReactNode;
}

/**
 * Stand-in for a block of the Live screen that is not built yet: a neutral
 * card with the title of the block. A block stops using it as soon as it is
 * built; delete this component with the last one.
 */
export function BlockPlaceholder({ title, aside }: BlockPlaceholderProps) {
  const titleId = useId();

  return (
    <Card as="section" className={styles.block} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {title}
        </h2>
        {aside}
      </div>
      <p className={styles.note}>{messages.live.placeholder}</p>
    </Card>
  );
}
