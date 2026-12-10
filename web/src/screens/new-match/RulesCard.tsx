import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { Card } from "../../ui/Card.tsx";
import {
  SegmentedControl,
  type SegmentedOption,
} from "../../ui/SegmentedControl.tsx";
import { DefenceToggles } from "./DefenceToggles.tsx";
import { FaultToggles } from "./FaultToggles.tsx";
import { GameMode } from "./GameModeCard.tsx";
import { formatRoundDuration } from "./format.ts";
import { ToggleSwitch } from "../../ui/ToggleSwitch.tsx";
import { roundChoices, withAlternateRoles, withRounds } from "./matchForm.ts";
import { useMatchForm } from "./matchFormContext.ts";
import styles from "./RulesCard.module.css";

const t = messages.newMatch.rules;

const roundOptions: SegmentedOption<number>[] = roundChoices.map((rounds) => ({
  value: rounds,
  label: String(rounds),
}));

/**
 * Rules card (design/DESIGN.md §6.3, item 3): the number of rounds, the
 * longest a round may last, Blue's budget, whether the two models swap
 * sides every round, and the faults Red may use.
 *
 * The rounds and the faults are choices, as in the design. The maximum round
 * duration and Blue's budget are shown as the design shows them, as text:
 * they are the referee's defaults, sent unchanged. The contract checks only
 * that they are not zero, and how a round of another length is split
 * between its phases, or what the budget counts, is not decided yet
 * (docs/read-api.md, open points 3 and 5).
 */
export function RulesCard() {
  const { form, update } = useMatchForm();
  const titleId = useId();
  const swapLabelId = useId();
  const swapDescriptionId = useId();
  const { max_round_duration_ms: maxRoundDuration } = form.kept;
  const budget = form.blueBudget;

  return (
    <Card as="section" aria-labelledby={titleId}>
      <div className={styles.settings}>
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        <div>
          <p className={styles.label}>{t.rounds}</p>
          <SegmentedControl
            label={t.rounds}
            options={roundOptions}
            value={form.rounds}
            onChange={(rounds) =>
              update((current) => withRounds(current, rounds))
            }
            size="md"
            mono
          />
        </div>
        <div>
          <p className={styles.label}>{t.maxRoundDuration}</p>
          <p className={styles.value}>
            {formatRoundDuration(maxRoundDuration)}
          </p>
        </div>
        <div>
          <p className={styles.label}>{t.blueBudget}</p>
          <p className={styles.value}>
            {t.budget(budget.tool_calls, budget.actions)}
          </p>
        </div>
      </div>
      <GameMode />
      <button
        type="button"
        className={styles.swap}
        aria-pressed={form.alternateRoles}
        aria-labelledby={swapLabelId}
        aria-describedby={swapDescriptionId}
        onClick={() =>
          update((current) =>
            withAlternateRoles(current, !current.alternateRoles),
          )
        }
      >
        <ToggleSwitch on={form.alternateRoles} />
        <span className={styles.swapText}>
          <span id={swapLabelId} className={styles.swapLabel}>
            {t.alternateRoles.label}
          </span>
          <span id={swapDescriptionId} className={styles.swapDescription}>
            {t.alternateRoles.description}
          </span>
        </span>
      </button>
      <FaultToggles />
      <DefenceToggles />
    </Card>
  );
}
