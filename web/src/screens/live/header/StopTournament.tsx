import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { ApiErrorState, useStopTournament } from "../../../api/index.ts";
import { messages } from "../../../i18n/index.ts";
import type { Tournament } from "../../../types/index.ts";
import styles from "./StopTournament.module.css";

const t = messages.live.stop;

/** A square, the sign of "stop", drawn like the other icons: stroke only. */
function StopIcon() {
  return (
    <svg
      className={styles.icon}
      viewBox="0 0 16 16"
      aria-hidden="true"
      focusable="false"
    >
      <rect
        x="3.5"
        y="3.5"
        width="9"
        height="9"
        rx="1.5"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
    </svg>
  );
}

interface StopTournamentProps {
  /** The latest tournament, as the API says (`useLatestTournament`). */
  tournament: Tournament;
}

/**
 * Stops the running tournament: `POST /api/tournaments/{id}/stop`. The
 * design has no control for it; it is a secondary button, not a red one,
 * since red and blue are the two sides.
 *
 * - **While the tournament runs**, the button asks for a confirmation first:
 *   an alert dialog under it, which says what a stop does and cannot undo.
 *   The focus moves to its safe choice, "Keep playing"; Escape and that
 *   choice close it and give the focus back to the button.
 * - **Confirmed**, the stop is sent once; its button says so and keeps the
 *   focus until the referee answers.
 * - **Stopped**: the API layer puts the stopped tournament in its cache, so
 *   the status line of the header says it at once, for everyone. Here, the
 *   button gives way to a short line that takes the focus.
 * - **Refused or failed**: the error of the API layer, under the button,
 *   which stays to try again. A stop sent again is harmless.
 *
 * Renders nothing for a tournament that is not running, unless this control
 * has something to say about it.
 */
export function StopTournament({ tournament }: StopTournamentProps) {
  const stop = useStopTournament();
  const [confirming, setConfirming] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const done = useRef<HTMLParagraphElement>(null);
  const dialogId = useId();
  const titleId = useId();
  const textId = useId();

  const running = tournament.status === "running";
  const stopped = stop.isSuccess && stop.data.id === tournament.id;
  const pending = stop.isPending;

  useEffect(() => {
    if (confirming) {
      keep.current?.focus();
    }
  }, [confirming]);

  useEffect(() => {
    if (stopped) {
      done.current?.focus();
    }
  }, [stopped]);

  if (stopped) {
    return (
      <div className={styles.stop}>
        <p ref={done} className={styles.done} tabIndex={-1}>
          {t.done}
        </p>
      </div>
    );
  }
  if (!running && stop.error === null) {
    return null;
  }

  const close = () => {
    setConfirming(false);
    opener.current?.focus();
  };

  const confirm = () => {
    stop.mutate(tournament.id, {
      onSuccess: () => setConfirming(false),
      onError: close,
    });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape" && !pending) {
      event.stopPropagation();
      close();
    }
  };

  return (
    <div className={styles.stop}>
      {running && (
        <button
          ref={opener}
          type="button"
          className={styles.button}
          aria-haspopup="dialog"
          aria-expanded={confirming}
          aria-controls={confirming ? dialogId : undefined}
          onClick={() => setConfirming(true)}
        >
          <StopIcon />
          {t.button}
        </button>
      )}
      {confirming && running && (
        <div
          id={dialogId}
          role="alertdialog"
          aria-labelledby={titleId}
          aria-describedby={textId}
          className={styles.dialog}
          onKeyDown={onKeyDown}
        >
          <h2 id={titleId} className={styles.title}>
            {t.confirm.title}
          </h2>
          <p id={textId} className={styles.text}>
            {t.confirm.text}
          </p>
          <div className={styles.actions}>
            <button
              ref={keep}
              type="button"
              className={styles.keep}
              aria-disabled={pending || undefined}
              onClick={pending ? undefined : close}
            >
              {t.confirm.cancel}
            </button>
            <button
              type="button"
              className={styles.confirm}
              aria-disabled={pending || undefined}
              onClick={pending ? undefined : confirm}
            >
              {pending ? t.confirm.busy : t.confirm.confirm}
            </button>
          </div>
        </div>
      )}
      {stop.error !== null && !confirming && (
        <ApiErrorState
          error={stop.error}
          action="write"
          variant="inline"
          titleAs="p"
          className={styles.error}
        />
      )}
    </div>
  );
}
