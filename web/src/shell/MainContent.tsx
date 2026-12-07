import type { ReactNode } from "react";
import styles from "./MainContent.module.css";
import { MAIN_CONTENT_ID } from "./mainContentFocus.ts";

interface MainContentProps {
  /** Layout-specific class (how the main area sits next to the navigation). */
  className?: string;
  /** The screen. Empty while its code loads. */
  children?: ReactNode;
}

/**
 * The main landmark shared by both layouts. Focusable from code only
 * (`tabIndex={-1}`), so the skip link and route changes can move focus to it.
 */
export function MainContent({ className, children }: MainContentProps) {
  return (
    <main
      id={MAIN_CONTENT_ID}
      tabIndex={-1}
      className={className ? `${styles.main} ${className}` : styles.main}
    >
      {children}
    </main>
  );
}
