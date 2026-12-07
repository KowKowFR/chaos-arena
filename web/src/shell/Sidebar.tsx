import { NavLink } from "react-router";
import { messages } from "../i18n/index.ts";
import { paths } from "../routing/paths.ts";
import { ThemeToggle } from "../theme/ThemeToggle.tsx";
import { ClusterStatusCard } from "./ClusterStatusCard.tsx";
import {
  LiveIcon,
  PlusIcon,
  ReplayIcon,
  ResultsIcon,
  UsageIcon,
} from "./icons.tsx";
import { LogoLink } from "./LogoLink.tsx";
import styles from "./Sidebar.module.css";

// Order of the design (design/reference/03-live.dc.html).
const items = [
  { to: paths.newMatch, label: messages.nav.newMatch, Icon: PlusIcon },
  { to: paths.live, label: messages.nav.live, Icon: LiveIcon },
  { to: paths.results, label: messages.nav.tournaments, Icon: ResultsIcon },
  { to: paths.replay, label: messages.nav.replays, Icon: ReplayIcon },
  { to: paths.usage, label: messages.nav.usage, Icon: UsageIcon },
];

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
        {items.map(({ to, label, Icon }) => (
          <NavLink key={to} to={to} className={styles.item}>
            <Icon />
            {label}
          </NavLink>
        ))}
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
