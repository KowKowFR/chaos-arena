import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { presets } from "../../rules/presets.ts";
import type { IntensityLevel, RulesPreset } from "../../types/index.ts";
import {
  SegmentedControl,
  type SegmentedOption,
} from "../../ui/SegmentedControl.tsx";
import { ToggleSwitch } from "../../ui/ToggleSwitch.tsx";
import styles from "./RulesCard.module.css";
import { withBlueBudget, withPreset, withRule } from "./matchForm.ts";
import { useMatchForm } from "./matchFormContext.ts";

const t = messages.newMatch.rules;

const presetOptions: SegmentedOption<RulesPreset>[] = presets.map((preset) => ({
  value: preset,
  label: t.presets[preset].label,
}));
const faultOptions: SegmentedOption<number>[] = [1, 2].map((value) => ({
  value,
  label: String(value),
}));
const intensityOptions: SegmentedOption<IntensityLevel>[] = (
  ["gentle", "full"] as const
).map((value) => ({ value, label: t.intensities[value] }));
const number = (values: readonly number[]): SegmentedOption<number>[] =>
  values.map((value) => ({ value, label: String(value) }));

interface SwitchRowProps {
  on: boolean;
  label: string;
  description: string;
  onToggle: () => void;
}

/** One rule that is on or off: a switch with what it means. */
function SwitchRow({ on, label, description, onToggle }: SwitchRowProps) {
  const labelId = useId();
  const descriptionId = useId();
  return (
    <button
      type="button"
      className={styles.swap}
      aria-pressed={on}
      aria-labelledby={labelId}
      aria-describedby={descriptionId}
      onClick={onToggle}
    >
      <ToggleSwitch on={on} />
      <span className={styles.swapText}>
        <span id={labelId} className={styles.swapLabel}>
          {label}
        </span>
        <span id={descriptionId} className={styles.swapDescription}>
          {description}
        </span>
      </span>
    </button>
  );
}

/**
 * The game mode: a preset of the rules of play (Max, Standard, Restricted)
 * or rules set one by one. Changing one rule makes the mode « À la carte ».
 * The safety floor of the referee is stated under it: it holds in every
 * mode.
 */
export function GameMode() {
  const { form, update } = useMatchForm();
  const { rules, blueBudget } = form;

  return (
    <div className={styles.mode}>
      <div>
        <p className={styles.label}>{t.mode}</p>
        <SegmentedControl
          label={t.mode}
          options={presetOptions}
          value={rules.preset}
          onChange={(preset) =>
            update((current) => withPreset(current, preset))
          }
          size="md"
        />
        <p className={styles.modeDescription} aria-live="polite">
          {t.presets[rules.preset].description}
        </p>
      </div>
      <div className={styles.modeSettings}>
        <div>
          <p className={styles.label}>{t.maxFaults}</p>
          <SegmentedControl
            label={t.maxFaults}
            options={faultOptions}
            value={rules.max_faults}
            onChange={(max_faults) =>
              update((current) => withRule(current, { max_faults }))
            }
            mono
          />
        </div>
        <div>
          <p className={styles.label}>{t.intensity}</p>
          <SegmentedControl
            label={t.intensity}
            options={intensityOptions}
            value={rules.intensity}
            onChange={(intensity) =>
              update((current) => withRule(current, { intensity }))
            }
          />
        </div>
        <div>
          <p className={styles.label}>{t.blueCalls}</p>
          <SegmentedControl
            label={t.blueCalls}
            options={number(unique([30, 50, blueBudget.tool_calls]))}
            value={blueBudget.tool_calls}
            onChange={(tool_calls) =>
              update((current) => withBlueBudget(current, { tool_calls }))
            }
            mono
          />
        </div>
        <div>
          <p className={styles.label}>{t.blueActions}</p>
          <SegmentedControl
            label={t.blueActions}
            options={number(unique([4, 8, blueBudget.actions]))}
            value={blueBudget.actions}
            onChange={(actions) =>
              update((current) => withBlueBudget(current, { actions }))
            }
            mono
          />
        </div>
      </div>
      <SwitchRow
        on={rules.referee_repairs}
        label={t.refereeRepairs.label}
        description={t.refereeRepairs.description}
        onToggle={() =>
          update((current) =>
            withRule(current, {
              referee_repairs: !current.rules.referee_repairs,
            }),
          )
        }
      />
      <SwitchRow
        on={rules.relaxed_pairs}
        label={t.relaxedPairs.label}
        description={t.relaxedPairs.description}
        onToggle={() =>
          update((current) =>
            withRule(current, { relaxed_pairs: !current.rules.relaxed_pairs }),
          )
        }
      />
      <p className={styles.safety}>{t.safety}</p>
    </div>
  );
}

/** `values` sorted, each once. */
function unique(values: readonly number[]): number[] {
  return [...new Set(values)].sort((a, b) => a - b);
}
