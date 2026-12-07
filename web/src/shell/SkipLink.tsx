import type { MouseEvent } from "react";
import { messages } from "../i18n/index.ts";
import { focusMainContent, MAIN_CONTENT_ID } from "./mainContentFocus.ts";
import styles from "./SkipLink.module.css";

/**
 * First focusable element of every page: lets keyboard users jump over the
 * navigation. Hidden until it receives focus.
 */
export function SkipLink() {
  const skip = (event: MouseEvent<HTMLAnchorElement>) => {
    // Move focus without touching the URL: a `#main-content` entry in the
    // history would be a navigation the user did not ask for.
    event.preventDefault();
    focusMainContent();
  };

  return (
    <a className={styles.skip} href={`#${MAIN_CONTENT_ID}`} onClick={skip}>
      {messages.nav.skipToContent}
    </a>
  );
}
