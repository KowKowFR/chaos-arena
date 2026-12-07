import type { ReactNode } from "react";
import styles from "./Notice.module.css";

interface NoticeProps {
  /** Page heading. */
  title: string;
  /** One sentence saying what happened. */
  text: string;
  /** Ways out: links or buttons. */
  children: ReactNode;
}

/** Short full-page message with its ways out: not found, failed screen. */
export function Notice({ title, text, children }: NoticeProps) {
  return (
    <div className={`ca-up ${styles.notice}`}>
      <h1 className={styles.title}>{title}</h1>
      <p className={styles.text}>{text}</p>
      <div className={styles.actions}>{children}</div>
    </div>
  );
}
