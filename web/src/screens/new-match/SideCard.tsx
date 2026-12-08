import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import type {
  Connection,
  ModelCatalogue,
  ModelInfo,
  Side,
} from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { OptionGroup, type OptionItem } from "../../ui/OptionGroup.tsx";
import { SegmentedControl } from "../../ui/SegmentedControl.tsx";
import { SideChip } from "../../ui/SideChip.tsx";
import { playerKinds, withSideKind, withSideModel } from "./matchForm.ts";
import { useMatchForm } from "./matchFormContext.ts";
import {
  baselines,
  isOffered,
  playedModel,
  speedBars,
  type BaselineId,
} from "./models.ts";
import styles from "./SideCard.module.css";
import { SpeedBars } from "./SpeedBars.tsx";

const t = messages.newMatch;

const kindOptions = playerKinds.map((kind) => ({
  value: kind,
  label: t.kinds[kind],
}));

/**
 * The badge and the description of a model row, which are copy of the UI
 * keyed by model id. A model this build has no copy for shows its name only.
 */
function modelCopy(id: string) {
  return Object.hasOwn(t.models, id)
    ? t.models[id as keyof typeof t.models]
    : undefined;
}

function modelOption(
  model: ModelInfo,
  side: Side,
  connection: Connection,
): OptionItem<string> {
  const copy = modelCopy(model.id);
  return {
    value: model.id,
    title: model.name,
    badge: copy ? <Badge>{copy.badge}</Badge> : undefined,
    description: copy?.description,
    trailing: Object.hasOwn(speedBars, model.speed) ? (
      <SpeedBars speed={speedBars[model.speed]} side={side} />
    ) : undefined,
    unavailable: isOffered(model, connection)
      ? undefined
      : t.notOffered(t.connection.modes[connection].name),
  };
}

/**
 * The models of the catalogue, in its order. Those the selected connection
 * does not offer stay listed, unavailable, with the reason.
 */
function modelOptions(
  catalogue: ModelCatalogue,
  side: Side,
  connection: Connection,
): OptionItem<string>[] {
  return catalogue.models.map((model) => modelOption(model, side, connection));
}

function baselineOptions(side: Side): OptionItem<BaselineId>[] {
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
 * the baseline, and with which model of the catalogue.
 */
export function SideCard({ side }: { side: Side }) {
  const { form, update, catalogue } = useMatchForm();
  const { kind, model: pick } = form.sides[side];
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
          options={modelOptions(catalogue, side, form.connection)}
          value={playedModel(catalogue, form.connection, pick)}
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
