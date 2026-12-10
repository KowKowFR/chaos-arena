import { Link, useLocation } from "react-router";
import { messages } from "../i18n/index.ts";
import { paths } from "../routing/paths.ts";
import { HelpIcon } from "./icons.tsx";
import styles from "./ScreenGuide.module.css";
import { screenOf } from "./screenGuide.ts";

const t = messages.guide;

/**
 * One plain sentence above every app screen that says what the screen
 * shows, and a link to the glossary of the Home page. Nothing on a screen
 * it has no sentence for.
 */
export function ScreenGuide() {
  const screen = screenOf(useLocation().pathname);
  if (screen === null) {
    return null;
  }
  return (
    <aside className={styles.guide} aria-label={t.label}>
      <HelpIcon />
      <p className={styles.text}>
        {t.screens[screen]}{" "}
        <Link to={`${paths.home}#glossary`} className={styles.link}>
          {t.glossary}
        </Link>
      </p>
    </aside>
  );
}
