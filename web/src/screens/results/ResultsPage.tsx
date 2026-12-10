/*
 * Results (design/DESIGN.md §6.5, design/reference/04-results.dc.html).
 *
 * DATA. `GET /api/tournaments/{id}/results` (docs/read-api.md), through
 * `useTournamentResults`, which refreshes it every few seconds while a
 * matchup of the series is being played. Everything on the screen comes
 * from that one document; the numbers the contract leaves to the UI (a rate
 * from its two counts, the advantage, the network faults) are derived in
 * stats.ts by its rules.
 *
 * WITHOUT AN ID (`/results`, the sidebar link). The contract has no list of
 * tournaments (open point 8). The screen asks `GET /api/usage?period=
 * tournament`, whose `tournament` is the latest tournament created, and
 * replaces the address with the results of that tournament. Without any
 * tournament it says so and links to the New match screen.
 *
 * TABS. One per matchup of the series, in the order of the API; what each
 * compares is in matchups.ts. The tab on show is the tournament of the
 * address, or the one named by `?matchup=<tournament id>`, which a click on
 * another tab writes without adding to the history or scrolling.
 */
import { useId, useMemo } from "react";
import { Link, Navigate, useParams, useSearchParams } from "react-router";
import { QueryView, useTournamentResults, useUsage } from "../../api/index.ts";
import { messages } from "../../i18n/index.ts";
import { paths, resultsPath, type ResultsParams } from "../../routing/paths.ts";
import type { TournamentId, TournamentResults } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { EmptyState } from "../../ui/EmptyState.tsx";
import { FaultBars } from "./FaultBars.tsx";
import { FaultTable } from "./FaultTable.tsx";
import { RoundsTable } from "./RoundsTable.tsx";
import { Standings } from "./Standings.tsx";
import { HeadToHeadCard } from "./HeadToHead.tsx";
import { KpiCards } from "./KpiCards.tsx";
import { kpisOf } from "./kpis.ts";
import {
  MATCHUP_PARAM,
  faultRows,
  isRunning,
  matchupTabs,
  overviewOf,
  selectedTab,
  statusesOf,
  type Overview,
} from "./matchups.ts";
import { MatchupStatusNotes } from "./MatchupStatusNotes.tsx";
import { MatchupTabs } from "./MatchupTabs.tsx";
import styles from "./ResultsPage.module.css";
import { Takeaways } from "./Takeaways.tsx";
import { latestLostRound, takeawaysOf } from "./takeaways.ts";

const t = messages.results;

/** "Series december-eval · 3 matchups · 33 of 60 rounds played". */
function overviewLine({ name, isSeries, matchups, played, total }: Overview) {
  return [
    name === null ? null : isSeries ? t.overview.series(name) : name,
    t.overview.matchups(matchups),
    played >= total
      ? t.overview.rounds(total)
      : t.overview.played(played, total),
  ]
    .filter((part) => part !== null)
    .join(t.separator);
}

/** The title, the series above it and, while a matchup runs, a badge. */
function PageHeader({ results }: { results: TournamentResults | null }) {
  return (
    <header className={`ca-up ${styles.header}`}>
      <div>
        {/* Always there, so that the title does not move when it fills. */}
        <p className={styles.eyebrow}>
          {results === null ? null : overviewLine(overviewOf(results))}
        </p>
        <h1 className={styles.title}>{t.title}</h1>
      </div>
      {results !== null && isRunning(results) && (
        <Badge tone="red" className={styles.badge}>
          <span className={`ca-live ${styles.dot}`} aria-hidden="true" />
          {t.running}
        </Badge>
      )}
    </header>
  );
}

/** The tabs and the panel of the tab on show. */
function ResultsBoard({ results }: { results: TournamentResults }) {
  const [searchParams, setSearchParams] = useSearchParams();
  const tabs = useMemo(() => matchupTabs(results), [results]);
  const tab = selectedTab(
    tabs,
    results.tournament_id,
    searchParams.get(MATCHUP_PARAM),
  );
  const rows = useMemo(() => (tab === null ? [] : faultRows(tab)), [tab]);
  const baseId = useId();

  if (tab === null) {
    return null;
  }

  const panelId = `${baseId}panel`;
  const tabIdOf = (id: TournamentId) => `${baseId}tab-${id}`;
  const select = (id: TournamentId) =>
    setSearchParams(
      (current) => {
        const next = new URLSearchParams(current);
        if (id === results.tournament_id) {
          next.delete(MATCHUP_PARAM);
        } else {
          next.set(MATCHUP_PARAM, id);
        }
        return next;
      },
      { replace: true, preventScrollReset: true },
    );

  return (
    <>
      <Standings results={results} className={`ca-up ${styles.delay1}`} />
      <div className={`ca-up ${styles.delay1} ${styles.tabs}`}>
        <MatchupTabs
          tabs={tabs}
          selected={tab.id}
          onSelect={select}
          panelId={panelId}
          tabIdOf={tabIdOf}
        />
      </div>
      <div
        role="tabpanel"
        id={panelId}
        aria-labelledby={tabIdOf(tab.id)}
        tabIndex={0}
        className={styles.panel}
      >
        <div className={`ca-up ${styles.delay1}`}>
          <p className={styles.question}>{tab.question}</p>
          {tab.unmatched !== null && (
            <p className={styles.note}>{t.unmatched[tab.unmatched]}</p>
          )}
          <MatchupStatusNotes statuses={statusesOf(tab, tabs)} />
        </div>
        {tab.matchup.head_to_head !== null && (
          <HeadToHeadCard
            compared={tab.matchup.head_to_head}
            className={`ca-up ${styles.delay2} ${styles.headToHead}`}
          />
        )}
        <div className={`ca-up ${styles.delay2} ${styles.kpis}`}>
          {/* Keyed by tab: the numbers count up again on a tab change. */}
          <KpiCards key={tab.id} kpis={kpisOf(tab)} />
        </div>
        <div className={`ca-up ${styles.delay3} ${styles.row}`}>
          <FaultBars rows={rows} a={tab.a} b={tab.b} className={styles.bars} />
          <Takeaways
            takeaways={takeawaysOf(tab, rows)}
            rule={
              tab.comparison === "single"
                ? t.takeaways.extremes
                : t.takeaways.gaps
            }
            lostRound={latestLostRound(tab.a.matchup)}
            className={styles.takeaways}
          />
        </div>
        <FaultTable
          tab={tab}
          rows={rows}
          className={`ca-up ${styles.delay3} ${styles.table}`}
        />
        <RoundsTable
          rounds={tab.a.matchup.rounds}
          className={`ca-up ${styles.delay3} ${styles.table}`}
        />
      </div>
    </>
  );
}

/**
 * `/results`: finds the latest tournament created and replaces the address
 * with its results.
 */
function LatestResults() {
  const usage = useUsage({ period: "tournament" });

  return (
    <QueryView
      query={usage}
      loadingLabel={t.latest.loading}
      isEmpty={(report) => report.tournament === null}
      empty={
        <EmptyState title={t.latest.empty} text={t.latest.emptyText}>
          <Link className={styles.action} to={paths.newMatch}>
            {t.latest.newMatch}
          </Link>
        </EmptyState>
      }
    >
      {(report) =>
        report.tournament === null ? null : (
          <Navigate to={resultsPath(report.tournament.id)} replace />
        )
      }
    </QueryView>
  );
}

/**
 * Results (design/DESIGN.md §6.5): how each matchup of a series went. The
 * header stays in place while the body follows the address: the latest
 * tournament without an id, the results of the tournament with one.
 */
export function ResultsPage() {
  const { tournamentId } = useParams<ResultsParams>();
  const results = useTournamentResults(tournamentId);

  return (
    <div className={styles.page}>
      <div className={styles.content}>
        <PageHeader results={results.data ?? null} />
        <div className={styles.body}>
          {tournamentId ? (
            <QueryView
              query={results}
              loadingLabel={t.loading}
              isEmpty={(data) => data.matchups.length === 0}
              empty={<EmptyState title={t.empty} />}
            >
              {(data) => <ResultsBoard results={data} />}
            </QueryView>
          ) : (
            <LatestResults />
          )}
        </div>
      </div>
    </div>
  );
}
