import type { ReactNode } from "react";
import { Outlet } from "react-router";
import styles from "./AppLayout.module.css";
import { MainContent } from "./MainContent.tsx";
import { ScreenGuide } from "./ScreenGuide.tsx";
import { Sidebar } from "./Sidebar.tsx";

function AppShell({ children }: { children?: ReactNode }) {
  return (
    <div className={styles.layout}>
      <Sidebar />
      <MainContent className={styles.main}>{children}</MainContent>
    </div>
  );
}

/**
 * Layout of the app screens (design/DESIGN.md §6): the sidebar next to the
 * screen, or above it below 768 px. The screen owns its padding and its
 * maximum width, which differ from one screen to the next in the design.
 */
export function AppLayout() {
  return (
    <AppShell>
      <ScreenGuide />
      <Outlet />
    </AppShell>
  );
}

/** The same layout with an empty main area, shown while the first screen loads. */
export function AppLayoutFallback() {
  return <AppShell />;
}
