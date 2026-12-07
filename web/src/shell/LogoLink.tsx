import { Link } from "react-router";
import { messages } from "../i18n/index.ts";
import { paths } from "../routing/paths.ts";
import styles from "./LogoLink.module.css";

interface LogoLinkProps {
  /** Where the logo sits: 28 px mark in the sidebar, 30 px in the top navigation. */
  variant: "sidebar" | "header";
}

/**
 * Logo of the interface chrome (design/DESIGN.md §2): the static mark, drawn
 * with the theme tokens, next to the product name. Links to Home.
 */
export function LogoLink({ variant }: LogoLinkProps) {
  const size = variant === "sidebar" ? 28 : 30;

  return (
    <Link to={paths.home} className={`${styles.logo} ${styles[variant]}`}>
      <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
        <circle
          className={styles.ring}
          cx="32"
          cy="32"
          r="29"
          fill="none"
          strokeWidth="2.5"
          strokeDasharray="3 5"
        />
        <path className={styles.red} d="M12 18h7l8 14-8 14h-7l8-14z" />
        <path className={styles.blue} d="M52 18h-7l-8 14 8 14h7l-8-14z" />
        <circle className={styles.dot} cx="32" cy="32" r="3.6" />
      </svg>
      {messages.app.name}
    </Link>
  );
}
