import { useRef, type KeyboardEvent } from "react";
import { messages } from "../../i18n/index.ts";
import type { TournamentId } from "../../types/index.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import type { MatchupTab } from "./matchups.ts";
import styles from "./MatchupTabs.module.css";

const t = messages.results.tabs;

interface MatchupTabsProps {
  tabs: readonly MatchupTab[];
  /** The tournament of the tab on show. */
  selected: TournamentId;
  onSelect: (id: TournamentId) => void;
  /** Id of the panel every tab controls. */
  panelId: string;
  /** Id of the tab of a tournament, which names the panel. */
  tabIdOf: (id: TournamentId) => string;
}

/** Where a key moves the selection, from `index` among `count` tabs. */
function target(key: string, index: number, count: number): number | null {
  switch (key) {
    case "ArrowRight":
      return (index + 1) % count;
    case "ArrowLeft":
      return (index - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/**
 * The tabs of the matchups (design/DESIGN.md §6.5): the segmented control
 * of the design with the semantics of tabs, since each one switches the
 * panel below it.
 *
 * Only the selected tab is in the tab order. The arrow keys move to the
 * previous or next tab and show it at once (the panel is already loaded),
 * Home and End to the first and the last. A matchup that is being played
 * carries a live dot, and says so to a screen reader.
 */
export function MatchupTabs({
  tabs,
  selected,
  onSelect,
  panelId,
  tabIdOf,
}: MatchupTabsProps) {
  const buttons = useRef(new Map<TournamentId, HTMLButtonElement>());

  const select = (id: TournamentId) => {
    if (id !== selected) {
      onSelect(id);
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = tabs.findIndex((tab) => tab.id === selected);
    const next = target(event.key, index, tabs.length);
    const tab = next === null ? undefined : tabs[next];
    if (tab === undefined) {
      return;
    }
    event.preventDefault();
    select(tab.id);
    buttons.current.get(tab.id)?.focus();
  };

  return (
    <div
      role="tablist"
      aria-label={t.label}
      className={styles.tablist}
      onKeyDown={onKeyDown}
    >
      {tabs.map((tab) => {
        const active = tab.id === selected;
        return (
          <button
            key={tab.id}
            ref={(button) => {
              if (button === null) {
                return;
              }
              buttons.current.set(tab.id, button);
              return () => {
                buttons.current.delete(tab.id);
              };
            }}
            type="button"
            role="tab"
            id={tabIdOf(tab.id)}
            aria-selected={active}
            aria-controls={panelId}
            tabIndex={active ? 0 : -1}
            className={styles.tab}
            onClick={() => select(tab.id)}
          >
            {tab.label}
            {tab.running && (
              <>
                <span className={`ca-live ${styles.dot}`} aria-hidden="true" />
                <VisuallyHidden>{t.running}</VisuallyHidden>
              </>
            )}
          </button>
        );
      })}
    </div>
  );
}
