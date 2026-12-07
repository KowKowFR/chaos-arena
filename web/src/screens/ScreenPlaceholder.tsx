import styles from "./ScreenPlaceholder.module.css";

interface ScreenPlaceholderProps {
  /** Screen title, from the i18n messages. */
  title: string;
}

/**
 * Stand-in for a screen that is not built yet: its title and nothing else.
 * A screen stops using it as soon as its real page lands; delete this
 * component with the last one.
 */
export function ScreenPlaceholder({ title }: ScreenPlaceholderProps) {
  return (
    <div className={styles.page}>
      <h1 className={`ca-up ${styles.title}`}>{title}</h1>
    </div>
  );
}
