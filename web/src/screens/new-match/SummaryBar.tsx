import { useId } from "react";
import { Link } from "react-router";
import {
  ApiErrorState,
  describeApiError,
  type ApiError,
} from "../../api/index.ts";
import { messages } from "../../i18n/index.ts";
import { paths } from "../../routing/paths.ts";
import type { Side } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { ErrorState } from "../../ui/ErrorState.tsx";
import { SideChip } from "../../ui/SideChip.tsx";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import { estimate } from "./estimate.ts";
import { useMatchForm } from "./matchFormContext.ts";
import { problemTexts } from "./problems.ts";
import { estimateLine, playerLabel } from "./summary.ts";
import styles from "./SummaryBar.module.css";
import { toTournamentConfig } from "./tournamentConfig.ts";
import { useLaunch } from "./useLaunch.ts";

const t = messages.newMatch;

/**
 * Whether a failed creation got no usable answer, so the tournament may have
 * started all the same: the cases `describeApiError` words as an unknown
 * outcome for a write (src/api/describeError.ts).
 */
function mayHaveStarted(error: ApiError): boolean {
  return (
    error.kind === "unreachable" ||
    error.kind === "timeout" ||
    error.kind === "invalid_response"
  );
}

/**
 * Why the match did not start. A match already running (409
 * `tournament_running`) is said in the words of this screen, with the way
 * to it; any other failure with the shared error state of the API layer,
 * which quotes the referee (an `invalid_config` names the rule it breaks).
 */
function LaunchError({ error }: { error: ApiError }) {
  const live = (label: string) => (
    <Link to={paths.live} className={styles.link}>
      {label}
    </Link>
  );

  if (error.code === "tournament_running") {
    const { quote, details } = describeApiError(error, "write");
    return (
      <ErrorState
        title={t.running.title}
        text={t.running.text}
        quote={quote}
        details={details}
      >
        {live(t.running.live)}
      </ErrorState>
    );
  }
  return (
    <ApiErrorState error={error} action="write">
      {mayHaveStarted(error) ? live(t.checkLive) : null}
    </ApiErrorState>
  );
}

function Player({ side, label }: { side: Side; label: string }) {
  return (
    <span className={styles.player}>
      <SideChip side={side} />
      <VisuallyHidden>{`${t.summary.sides[side]} `}</VisuallyHidden>
      {label}
    </span>
  );
}

/**
 * Summary bar (design/DESIGN.md §6.3, item 4): the matchup, the number of
 * rounds and what they are expected to take, and the launch button.
 *
 * The button waits while the configuration breaks a rule of the referee,
 * listed under the summary, and while the creation is under way. It stays
 * focusable either way (`aria-disabled`), so the reason can be read and the
 * focus is not lost while the match starts.
 */
export function SummaryBar() {
  const { form, catalogue } = useMatchForm();
  const config = toTournamentConfig(form, catalogue);
  const problems = problemTexts(config, catalogue);
  const line = estimateLine(config.rounds, estimate(catalogue, config));
  const launch = useLaunch();
  const problemsId = useId();
  const blocked = problems.length > 0;
  const waiting = blocked || launch.pending;

  return (
    <div className={styles.area}>
      <Card
        as="section"
        elevated
        className={styles.bar}
        aria-label={t.summary.label}
      >
        <div className={styles.summary}>
          <p className={styles.matchup}>
            <Player side="red" label={playerLabel(catalogue, config, "red")} />
            <span className={styles.versus}>{t.summary.versus}</span>
            <Player
              side="blue"
              label={playerLabel(catalogue, config, "blue")}
            />
          </p>
          <p className={styles.details} aria-live="polite">
            <span>{line.text}</span>
            {line.estimated ? (
              <Badge tone="amber">{t.summary.estimate}</Badge>
            ) : null}
          </p>
          {blocked ? (
            <ul id={problemsId} className={styles.problems}>
              {problems.map((problem) => (
                <li key={problem}>{problem}</li>
              ))}
            </ul>
          ) : null}
        </div>
        <button
          type="button"
          className={classNames(
            styles.launch,
            launch.pending && styles.pending,
          )}
          aria-disabled={waiting || undefined}
          aria-describedby={blocked ? problemsId : undefined}
          onClick={() => {
            if (!waiting) {
              launch.start(config);
            }
          }}
        >
          {launch.pending ? t.summary.launching : t.summary.launch}
        </button>
      </Card>
      {launch.error ? <LaunchError error={launch.error} /> : null}
    </div>
  );
}
