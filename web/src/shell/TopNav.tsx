import { Link, NavLink } from "react-router";
import { messages } from "../i18n/index.ts";
import { paths } from "../routing/paths.ts";
import { ThemeToggle } from "../theme/ThemeToggle.tsx";
import { LogoLink } from "./LogoLink.tsx";
import styles from "./TopNav.module.css";

/**
 * Top navigation of the marketing pages (design/DESIGN.md §6.2): logo, Live
 * with its live dot, Tournaments, Usage, Brand, the theme toggle and the
 * primary "Start a match" action. Wraps on narrow screens.
 */
export function TopNav() {
  return (
    <header className={styles.header}>
      <LogoLink variant="header" />
      <nav className={styles.nav} aria-label={messages.nav.label}>
        <NavLink to={paths.live} className={styles.link}>
          <span className={`ca-live ${styles.liveDot}`} aria-hidden="true" />
          {messages.nav.live}
        </NavLink>
        <NavLink to={paths.results} className={styles.link}>
          {messages.nav.tournaments}
        </NavLink>
        <NavLink to={paths.usage} className={styles.link}>
          {messages.nav.usage}
        </NavLink>
        <NavLink to={paths.brand} className={styles.link}>
          {messages.nav.brand}
        </NavLink>
        <span className={styles.toggle}>
          <ThemeToggle />
        </span>
        <Link to={paths.newMatch} className={styles.cta}>
          {messages.nav.startMatch}
        </Link>
      </nav>
    </header>
  );
}
