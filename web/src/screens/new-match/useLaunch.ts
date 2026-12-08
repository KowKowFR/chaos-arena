import { useRef } from "react";
import { useNavigate } from "react-router";
import { useCreateTournament, type ApiError } from "../../api/index.ts";
import { paths } from "../../routing/paths.ts";
import type { TournamentConfig } from "../../types/index.ts";

export interface Launch {
  /**
   * Creates the tournament with `config`, then goes to the Live screen. Sends
   * nothing while a creation is under way or once one succeeded.
   */
  start: (config: TournamentConfig) => void;
  /** A creation is under way. */
  pending: boolean;
  /** Why the latest creation failed; `null` before one and once it succeeded. */
  error: ApiError | null;
}

/**
 * Starts the match: `POST /api/tournaments` with the configuration, then the
 * Live screen.
 *
 * A creation is not idempotent (docs/read-api.md, open point 11), so a
 * double click must never send two. The guard is a ref, set in the click
 * itself: `pending` only reaches the button with the next render, after a
 * fast second click may already have arrived. It is released by a failure,
 * so the user can try again, and kept after a success, as the screen goes.
 */
export function useLaunch(): Launch {
  const create = useCreateTournament();
  const navigate = useNavigate();
  const sending = useRef(false);

  const start = (config: TournamentConfig) => {
    if (sending.current) {
      return;
    }
    sending.current = true;
    create.mutate(config, {
      onSuccess: () => {
        void navigate(paths.live);
      },
      onError: () => {
        sending.current = false;
      },
    });
  };

  return { start, pending: create.isPending, error: create.error };
}
