import type { ReactNode } from "react";
import { Outlet } from "react-router";
import { MainContent } from "./MainContent.tsx";
import { TopNav } from "./TopNav.tsx";

function MarketingShell({ children }: { children?: ReactNode }) {
  return (
    <>
      <TopNav />
      <MainContent>{children}</MainContent>
    </>
  );
}

/**
 * Layout of the marketing pages (design/DESIGN.md §6): the top navigation
 * above the page. The page owns its sections, widths and padding.
 */
export function MarketingLayout() {
  return (
    <MarketingShell>
      <Outlet />
    </MarketingShell>
  );
}

/** The same layout with an empty main area, shown while the first page loads. */
export function MarketingLayoutFallback() {
  return <MarketingShell />;
}
