import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import type { Side } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { OptionGroup, type OptionItem } from "../../ui/OptionGroup.tsx";
import { SegmentedControl } from "../../ui/SegmentedControl.tsx";
import { SideChip } from "../../ui/SideChip.tsx";
import { playerKinds, withSideKind, withSideModel } from "./matchForm.ts";
import { useMatchForm } from "./matchFormContext.ts";
import { baselines, models, type ModelId } from "./models.ts";
import styles from "./SideCard.module.css";
import { SpeedBars } from "./SpeedBars.tsx";

const t = messages.newMatch;

const kindOptions = playerKinds.map((kind) => ({
  value: kind,
  label: t.kinds[kind],
}));

function modelOptions(side: Side): OptionItem<ModelId>[] {
  return models.map((model) => ({
    value: model.id,
    title: t.models[model.id].name,
    badge: <Badge>{t.models[model.id].badge}</Badge>,
    description: t.models[model.id].description,
    trailing: <SpeedBars speed={model.speed} side={side} />,
  }));
}

function baselineOptions(side: Side): OptionItem<string>[] {
  const baseline = baselines[side];
  return [
    {
      value: baseline,
      title: t.baselines[baseline].name,
      badge: <Badge>{t.baselineBadge}</Badge>,
      description: t.baselines[baseline].description,
    },
  ];
}

/**
 * Card of one side (design/DESIGN.md §6.3, item 1): who plays it, an AI or
 * the baseline, and with which model.
 */
export function SideCard({ side }: { side: Side }) {
  const { form, update } = useMatchForm();
  const { kind, model } = form.sides[side];
  const titleId = useId();
  const listTitleId = useId();

  return (
    <Card as="section" className={styles.card} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          <SideChip side={side} />
          {t.sides[side].title}
        </h2>
        <SegmentedControl
          label={t.sides[side].kindLabel}
          options={kindOptions}
          value={kind}
          onChange={(next) =>
            update((current) => withSideKind(current, side, next))
          }
        />
      </div>
      <p className={styles.description}>{t.sides[side][kind]}</p>

      <p id={listTitleId} className={styles.listTitle}>
        {t.listTitles[kind]}
      </p>
      {kind === "ai" ? (
        <OptionGroup
          className={styles.list}
          labelledBy={`${titleId} ${listTitleId}`}
          accent={side}
          options={modelOptions(side)}
          value={model}
          onChange={(next) =>
            update((current) => withSideModel(current, side, next))
          }
        />
      ) : (
        // A side has one baseline: the row is shown selected, there is
        // nothing to switch to.
        <OptionGroup
          className={styles.list}
          labelledBy={`${titleId} ${listTitleId}`}
          accent={side}
          options={baselineOptions(side)}
          value={baselines[side]}
          onChange={() => {}}
        />
      )}
    </Card>
  );
}
