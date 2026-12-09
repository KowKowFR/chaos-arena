import { useId, useState } from "react";
import { previewOutput } from "../../../format/text.ts";
import { messages } from "../../../i18n/index.ts";
import styles from "./Activity.module.css";

const t = messages.live.searches;

interface OutputProps {
  /** The output of the tool, already made safe to print. */
  text: string;
  /** Called when the reader opens the whole output. */
  onExpand: () => void;
}

/**
 * The output of a tool: its first lines, and a button for the rest. Always
 * a text node: whatever the output holds, it is never parsed as markup.
 */
export function Output({ text, onExpand }: OutputProps) {
  const [expanded, setExpanded] = useState(false);
  const outputId = useId();
  if (text === "") {
    return <span>{t.noOutput}</span>;
  }
  const { shown, hidden } = previewOutput(text);

  return (
    <>
      <samp id={outputId} className={styles.output}>
        {expanded || hidden === 0 ? text : `${shown}…`}
      </samp>
      {hidden > 0 && (
        <button
          type="button"
          className={styles.more}
          aria-expanded={expanded}
          aria-controls={outputId}
          onClick={() => {
            if (!expanded) {
              onExpand();
            }
            setExpanded(!expanded);
          }}
        >
          {expanded ? t.showLess : t.showAll(hidden)}
        </button>
      )}
    </>
  );
}
