import { Link, NavLink } from "react-router";
import { messages } from "../i18n/index.ts";
import { paths } from "../routing/paths.ts";
import { ThemeToggle } from "../theme/ThemeToggle.tsx";
import { ClusterStatusCard } from "./ClusterStatusCard.tsx";
import {
  HelpIcon,
  LiveIcon,
  PlusIcon,
  ReplayIcon,
  ResultsIcon,
  UsageIcon,
} from "./icons.tsx";
import { LogoLink } from "./LogoLink.tsx";
import styles from "./Sidebar.module.css";

const { hints } = messages.nav;

// Order of the design (design/reference/03-live.dc.html), each with a line
// that says what the screen is for.
const items = [
  {
    to: paths.newMatch,
    label: messages.nav.newMatch,
    hint: hints.newMatch,
    Icon: PlusIcon,
  },
  {
    to: paths.live,
    label: messages.nav.live,
    hint: hints.live,
    Icon: LiveIcon,
  },
  {
    to: paths.results,
    label: messages.nav.tournaments,
    hint: hints.tournaments,
    Icon: ResultsIcon,
  },
  {
    to: paths.replay,
    label: messages.nav.replays,
    hint: hints.replays,
    Icon: ReplayIcon,
  },
  {
    to: paths.usage,
    label: messages.nav.usage,
    hint: hints.usage,
    Icon: UsageIcon,
  },
];

/** The glossary of the Home page. */
const GLOSSARY = `${paths.home}#glossary`;

/** The attacks and their counters, on the Home page. */
export const ATTACKS = `${paths.home}#attacks`;

/**
 * Navigation of the app screens (design/DESIGN.md §4): logo, one link per
 * screen, then the cluster status card and the theme toggle. A column on the
 * left from 768 px up, a block above the content below.
 *
 * `NavLink` sets `aria-current="page"` on the link of the current screen
 * (also on its sub-paths, e.g. `/results/4`); the active style hangs on that
 * attribute.
 */
export function Sidebar() {
  return (
    <header className={styles.sidebar}>
      <div className={styles.logo}>
        <LogoLink variant="sidebar" />
      </div>
      <nav className={styles.nav} aria-label={messages.nav.label}>
        {items.map(({ to, label, hint, Icon }) => (
          <NavLink key={to} to={to} className={styles.item}>
            <Icon />
            <span className={styles.text}>
              {label}
              <span className={styles.hint} aria-hidden="true">
                {hint}
              </span>
            </span>
          </NavLink>
        ))}
        <Link to={ATTACKS} className={`${styles.item} ${styles.help}`}>
          <HelpIcon />
          <span className={styles.text}>
            {messages.nav.attacks}
            <span className={styles.hint} aria-hidden="true">
              {hints.attacks}
            </span>
          </span>
        </Link>
        <Link to={GLOSSARY} className={`${styles.item} ${styles.help}`}>
          <HelpIcon />
          <span className={styles.text}>
            {messages.nav.glossary}
            <span className={styles.hint} aria-hidden="true">
              {hints.glossary}
            </span>
          </span>
        </Link>
      </nav>
      <div className={styles.footer}>
        <div className={styles.status}>
          <ClusterStatusCard />
        </div>
        <ThemeToggle labelled />
      </div>
    </header>
  );
}
