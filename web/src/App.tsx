import styles from "./App.module.css";
import { messages } from "./i18n/index.ts";
import { ThemeToggle } from "./theme/ThemeToggle.tsx";

const t = messages.tokens;

// Color tokens of design/tokens.css, in the order of the specification.
const colorTokens = [
  { name: "--bg", role: t.colors.bg },
  { name: "--sf", role: t.colors.sf },
  { name: "--sf2", role: t.colors.sf2 },
  { name: "--bd", role: t.colors.bd },
  { name: "--tx", role: t.colors.tx },
  { name: "--mu", role: t.colors.mu },
  { name: "--re", role: t.colors.re },
  { name: "--bl", role: t.colors.bl },
  { name: "--gr", role: t.colors.gr },
  { name: "--am", role: t.colors.am },
  { name: "--reS", role: t.colors.reS },
  { name: "--blS", role: t.colors.blS },
];

const sansWeights = [
  { weight: 400, label: t.sansWeights.regular },
  { weight: 500, label: t.sansWeights.medium },
  { weight: 600, label: t.sansWeights.semibold },
  { weight: 700, label: t.sansWeights.bold },
];

const monoSamples = [
  { weight: 400, sample: t.monoSamples.regular },
  { weight: 500, sample: t.monoSamples.medium },
];

/**
 * Placeholder screen: shows the design tokens so both themes can be checked
 * until the app shell and the real screens replace it.
 */
export function App() {
  return (
    <main className={styles.page}>
      <header className={styles.header}>
        <div>
          <h1 className={styles.title}>{messages.app.name}</h1>
          <p className={styles.tagline}>{messages.app.tagline}</p>
        </div>
        <ThemeToggle />
      </header>

      <section className={styles.card} aria-labelledby="tokens-colors">
        <h2 id="tokens-colors" className={styles.cardTitle}>
          {t.colorsTitle}
        </h2>
        <ul className={styles.swatches}>
          {colorTokens.map((token) => (
            <li key={token.name}>
              <div
                className={styles.swatch}
                style={{ background: `var(${token.name})` }}
              />
              <code className={styles.tokenName}>{token.name}</code>
              <span className={styles.caption}>{token.role}</span>
            </li>
          ))}
        </ul>
      </section>

      <section className={styles.card} aria-labelledby="tokens-typography">
        <h2 id="tokens-typography" className={styles.cardTitle}>
          {t.typographyTitle}
        </h2>
        <div className={styles.specimens}>
          <div>
            <p className={styles.sansSamples}>
              {sansWeights.map(({ weight, label }) => (
                <span key={weight} style={{ fontWeight: weight }}>
                  {label}
                </span>
              ))}
            </p>
            <p className={styles.caption}>{t.sansCaption}</p>
          </div>
          <div>
            <p className={styles.monoSamples}>
              {monoSamples.map(({ weight, sample }) => (
                <code key={weight} style={{ fontWeight: weight }}>
                  {sample}
                </code>
              ))}
            </p>
            <p className={styles.caption}>{t.monoCaption}</p>
          </div>
          <div>
            <p className={`${styles.numbers} tabular-nums`}>
              {t.numbersSamples.map((sample) => (
                <span key={sample}>{sample}</span>
              ))}
            </p>
            <p className={styles.caption}>{t.numbersCaption}</p>
          </div>
        </div>
      </section>
    </main>
  );
}
