import { Jargon } from "../ui/Jargon.tsx";
import { useId } from "react";
import { messages } from "../i18n/index.ts";
import { classNames } from "../ui/classNames.ts";
import styles from "./Body.module.css";
import { bodyState, organs, type BodyInput, type Organ } from "./body.ts";

const t = messages.fight.body;

/** Where each organ sits on the drawing (viewBox 0 0 200 300). */
const SPOT: Record<Organ, { x: number; y: number }> = {
  brain: { x: 100, y: 34 },
  shortMemory: { x: 84, y: 52 },
  longMemory: { x: 116, y: 52 },
  nerves: { x: 100, y: 150 },
  skin: { x: 150, y: 210 },
  cells: { x: 88, y: 150 },
  dna: { x: 70, y: 112 },
  vitals: { x: 118, y: 112 },
};

/** A few red blood cells rushing around a hurt organ. */
function BloodCells({ organ }: { organ: Organ }) {
  const { x, y } = SPOT[organ];
  return (
    <g className={styles.blood} aria-hidden="true">
      {[0, 1, 2, 3, 4, 5].map((index) => {
        const angle = (index / 6) * Math.PI * 2;
        return (
          <ellipse
            key={index}
            cx={x + Math.cos(angle) * 16}
            cy={y + Math.sin(angle) * 12}
            rx={3.2}
            ry={2.2}
            style={{ animationDelay: `${index * 0.15}s` }}
          />
        );
      })}
    </g>
  );
}

/** The drawing: an original, plain silhouette with its organs. */
function Silhouette({
  hit,
  unwell,
  drawersOpen,
}: {
  hit: readonly Organ[];
  unwell: boolean;
  drawersOpen: boolean;
}) {
  const on = (organ: Organ) => hit.includes(organ);
  const cls = (organ: Organ) =>
    classNames(styles.organ, on(organ) && styles.hit);
  return (
    <svg viewBox="0 0 200 300" className={styles.svg} aria-hidden="true">
      {/* Skin: the outline of the body. */}
      <g className={classNames(styles.skin, on("skin") && styles.hitSkin)}>
        <circle cx="100" cy="44" r="30" />
        <path d="M64 86 Q100 74 136 86 L146 186 Q100 198 54 186 Z" />
        <path d="M64 90 L36 160 L46 164 L72 108" />
        <path d="M136 90 L164 160 L154 164 L128 108" />
        <path d="M70 188 L66 282 L84 282 L96 196" />
        <path d="M130 188 L134 282 L116 282 L104 196" />
      </g>
      {/* Nerves: the spine and its branches. */}
      <g
        className={classNames(styles.nerves, on("nerves") && styles.hitNerves)}
      >
        <path d="M100 72 L100 186" />
        <path d="M100 96 L52 156 M100 96 L148 156" />
        <path d="M100 186 L76 276 M100 186 L124 276" />
      </g>
      <ellipse className={cls("brain")} cx="100" cy="34" rx="20" ry="12" />
      <circle className={cls("shortMemory")} cx="84" cy="54" r="6" />
      <circle className={cls("longMemory")} cx="116" cy="54" r="6" />
      {/* Organs and cells. */}
      <g className={cls("cells")}>
        <circle cx="86" cy="140" r="9" />
        <circle cx="106" cy="150" r="7" />
        <circle cx="92" cy="164" r="6" />
        <circle cx="112" cy="168" r="5" />
      </g>
      {/* DNA: a small helix. */}
      <path
        className={classNames(styles.dna, on("dna") && styles.hitDna)}
        d="M64 100 C76 106 64 112 76 118 C64 124 76 130 64 136 M76 100 C64 106 76 112 64 118 C76 124 64 130 76 136"
      />
      {/* Vital signs: the heart and its pulse. */}
      <path
        className={classNames(styles.heart, unwell && styles.fever)}
        d="M118 120 C108 110 108 100 116 100 C120 100 122 104 122 106 C122 104 124 100 128 100 C136 100 136 110 126 120 L122 124 Z"
      />
      {/* The memory drawers, open while Blue reads the logs. */}
      <g className={classNames(styles.drawers, drawersOpen && styles.open)}>
        <rect x="150" y="26" width="34" height="12" rx="2" />
        <rect x="150" y="40" width="34" height="12" rx="2" />
        <rect x="150" y="54" width="34" height="12" rx="2" />
      </g>
      {hit.map((organ) => (
        <BloodCells key={organ} organ={organ} />
      ))}
    </svg>
  );
}

/**
 * The application as a human body (design/DESIGN.md has no body; the art is
 * original): the organ Red hurt, once the round is over, the symptoms
 * before that, what Blue is doing as the immune system, and the legend
 * « corps ↔ informatique ↔ fonction ».
 */
export function BodyView({ input }: { input: BodyInput }) {
  const titleId = useId();
  const state = bodyState(input);
  return (
    <section className={styles.panel} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.title}>
        {t.title}
      </h3>
      <p className={styles.intro}>{t.intro}</p>
      <div className={styles.layout}>
        <Silhouette
          hit={state.hit}
          unwell={state.unwell}
          drawersOpen={state.drawersOpen}
        />
        <div className={styles.status} aria-live="polite">
          {state.hit.length > 0 ? (
            state.hit.map((organ) => (
              <p key={organ} className={styles.hitLine}>
                {t.hit(t.organs[organ].body)}
                <span className={styles.muted}> ({t.organs[organ].it})</span>
              </p>
            ))
          ) : (
            <p className={styles.muted}>{t.secret}</p>
          )}
          {state.symptoms.length > 0 ? (
            <ul className={styles.symptoms}>
              {state.symptoms.map((symptom) => (
                <li key={symptom}>
                  <Jargon text={symptom} />
                </li>
              ))}
            </ul>
          ) : (
            <p className={styles.muted}>{t.healthy}</p>
          )}
          {state.care !== null && (
            <p>
              <b className={styles.blue}>{t.healing}</b>{" "}
              <Jargon text={state.care} />
            </p>
          )}
          {state.drawersOpen && <p className={styles.muted}>{t.drawers}</p>}
        </div>
      </div>
      <table className={styles.legend}>
        <caption className={styles.legendTitle}>{t.legendTitle}</caption>
        <thead>
          <tr>
            <th scope="col">{t.columns.body}</th>
            <th scope="col">{t.columns.it}</th>
            <th scope="col">{t.columns.role}</th>
          </tr>
        </thead>
        <tbody>
          {organs.map((organ) => {
            const row = t.organs[organ];
            return (
              <tr
                key={organ}
                className={classNames(
                  state.hit.includes(organ) && styles.rowHit,
                )}
              >
                <th scope="row">{row.body}</th>
                <td>{row.it}</td>
                <td>
                  {row.role}
                  {row.fault && (
                    <span className={styles.fault}>{row.fault}</span>
                  )}
                </td>
              </tr>
            );
          })}
          {t.extras.map((row) => (
            <tr key={row.body}>
              <th scope="row">{row.body}</th>
              <td>{row.it}</td>
              <td>{row.role}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
