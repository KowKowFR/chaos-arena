import { useState } from "react";
import { QueryView, useModels, useUsageWithLive } from "../../api/index.ts";
import { messages } from "../../i18n/index.ts";
import { selectCurrentRoundId, useLive } from "../../live/index.ts";
import type { UsagePeriod } from "../../types/index.ts";
import { SegmentedControl } from "../../ui/SegmentedControl.tsx";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import { modelNames } from "./models.ts";
import {
  DEFAULT_PERIOD,
  PERIODS,
  selectLiveTournamentId,
  usageScope,
} from "./period.ts";
import { UsageReportView } from "./UsageReportView.tsx";
import styles from "./UsagePage.module.css";
import { useShownReport } from "./useShownReport.ts";

const t = messages.usage;

const PERIOD_OPTIONS = PERIODS.map((period) => ({
  value: period,
  label: t.periods[period],
}));

/**
 * Usage (design/DESIGN.md §6.7, design/reference/06-usage.dc.html): how
 * many tokens and credits the two agents spend, on which models, and
 * whether the month's API credits will last.
 *
 * Everything comes from `GET /api/usage` for the period selected (see
 * `period.ts` for its scope), and the figures move with the `llm.usage`
 * events of the live stream counted after the report (`useUsageWithLive`,
 * which never counts a call twice). The report is fetched again every ten
 * seconds while its tournament runs; what the stream does not bring up to
 * date (the chart, the budget, the efficiency and the rounds opened since)
 * moves with it.
 *
 * The screen name is the `<h1>`, as on every screen; the two lines of the
 * mockup's header are under it.
 */
export function UsagePage() {
  const [period, setPeriod] = useState<UsagePeriod>(DEFAULT_PERIOD);
  const roundId = useLive(selectCurrentRoundId);
  const tournamentId = useLive(selectLiveTournamentId);
  const connection = useLive();
  const query = useShownReport(
    useUsageWithLive(usageScope(period, roundId, tournamentId)),
    period,
  );
  const names = modelNames(useModels().data);

  return (
    <div className={styles.page}>
      <div className={styles.content}>
        <header className={`ca-up ${styles.header}`}>
          <hgroup>
            <VisuallyHidden as="h1">{t.title}</VisuallyHidden>
            <p className={styles.eyebrow}>{t.eyebrow}</p>
            <p className={styles.heading}>{t.heading}</p>
          </hgroup>
          <SegmentedControl
            className={styles.periods}
            label={t.periods.label}
            options={PERIOD_OPTIONS}
            value={period}
            onChange={setPeriod}
          />
        </header>

        <div className={styles.report}>
          <QueryView query={query} loadingLabel={t.loading}>
            {(report) => (
              <UsageReportView
                report={report}
                names={names}
                connection={connection}
                receivedAt={query.dataUpdatedAt}
              />
            )}
          </QueryView>
        </div>
      </div>
    </div>
  );
}
