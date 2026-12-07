import { messages } from "../i18n/index.ts";
import { useTheme } from "./theme.ts";
import styles from "./ThemeToggle.module.css";

const iconProps = {
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.8,
  strokeLinecap: "round",
  strokeLinejoin: "round",
  "aria-hidden": true,
} as const;

function SunIcon({ size }: { size: number }) {
  return (
    <svg {...iconProps} width={size} height={size}>
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
    </svg>
  );
}

function MoonIcon({ size }: { size: number }) {
  return (
    <svg {...iconProps} width={size} height={size}>
      <path d="M20 14.5A8 8 0 019.5 4 8 8 0 1020 14.5z" />
    </svg>
  );
}

interface ThemeToggleProps {
  /**
   * Shows a text label next to the icon (sidebar variant). Defaults to the
   * icon-only button.
   */
  labelled?: boolean;
}

/**
 * Button that switches between the light and dark themes. The icon shows the
 * theme the click leads to.
 *
 * Icon-only: assistive technology gets a fixed name and the pressed state.
 * Labelled: the visible label names the theme the click leads to and is the
 * accessible name, so the button carries no pressed state (a name that
 * changes and a pressed state would contradict each other).
 */
export function ThemeToggle({ labelled = false }: ThemeToggleProps) {
  const { theme, toggleTheme } = useTheme();
  const dark = theme === "dark";

  if (labelled) {
    return (
      <button type="button" className={styles.labelled} onClick={toggleTheme}>
        {dark ? <SunIcon size={16} /> : <MoonIcon size={16} />}
        {dark ? messages.theme.switchToLight : messages.theme.switchToDark}
      </button>
    );
  }

  return (
    <button
      type="button"
      className={styles.toggle}
      aria-label={messages.theme.darkToggle}
      aria-pressed={dark}
      onClick={toggleTheme}
    >
      {dark ? <SunIcon size={17} /> : <MoonIcon size={17} />}
    </button>
  );
}
