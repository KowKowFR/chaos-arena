import { Attacks } from "../home/Attacks.tsx";
import { Glossary } from "../home/Glossary.tsx";
import styles from "./HelpPages.module.css";

/** « Attaques et parades », as a screen of its own with the sidebar. */
export function AttacksPage() {
  return (
    <div className={styles.page}>
      <Attacks />
    </div>
  );
}

/** The glossary, as a screen of its own with the sidebar. */
export function GlossaryPage() {
  return (
    <div className={styles.page}>
      <Glossary />
    </div>
  );
}
