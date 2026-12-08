import type { UseQueryResult } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { messages } from "../i18n/index.ts";
import { LoadingState } from "../ui/LoadingState.tsx";
import { StaleNotice } from "../ui/StaleNotice.tsx";
import type { StateTitleElement, StateVariant } from "../ui/stateProps.ts";
import { ApiErrorState } from "./ApiErrorState.tsx";
import { describeApiError } from "./describeError.ts";
import type { ApiError } from "./error.ts";
import { clockTime, viewOf } from "./view.ts";

interface QueryViewProps<T> {
  /** The result of a hook of the API layer. */
  query: UseQueryResult<T, ApiError>;
  /** Renders the data, once there is some. */
  children: (data: T) => ReactNode;
  /** What is loading, as a sentence: "Loading the results…". */
  loadingLabel?: string;
  /** Whether the data holds nothing to show. */
  isEmpty?: (data: T) => boolean;
  /** Shown in place of the data when `isEmpty` says so: an `EmptyState`. */
  empty?: ReactNode;
  /** Shown while the hook has no id and requests nothing. Nothing by default. */
  idle?: ReactNode;
  /** Element of the error title: see `StateTitleElement`. */
  titleAs?: StateTitleElement;
  /** `inline` inside a card that already has its surface. */
  variant?: StateVariant;
}

/**
 * Shows a query of the API layer: the one way a screen turns a hook into
 * what the user sees, so that loading, failure, emptiness and old data look
 * and behave the same everywhere.
 *
 * ```tsx
 * const results = useTournamentResults(tournamentId);
 * return (
 *   <QueryView query={results} loadingLabel={messages.results.loading}>
 *     {(data) => <Matchups results={data} />}
 *   </QueryView>
 * );
 * ```
 *
 * - Loading: a `LoadingState`, which says that the referee is not answering
 *   once an attempt failed and another one follows.
 * - Failed: an `ApiErrorState`, with "Try again" when trying again can help.
 *   While that retry runs the message stays in place and the button keeps
 *   the focus.
 * - Loaded, then a refresh failed: the data stays, under a `StaleNotice`
 *   that says since when it is old.
 * - Loaded and empty: the `empty` node.
 *
 * A block that cannot use the component (a chart that draws its own
 * placeholder) follows the same states with `viewOf(query)`.
 */
export function QueryView<T>({
  query,
  children,
  loadingLabel = messages.api.loading,
  isEmpty,
  empty = null,
  idle = null,
  titleAs,
  variant,
}: QueryViewProps<T>) {
  // The failure the user asked to retry, shown until that retry settles:
  // without data, TanStack Query forgets the error as soon as the new
  // attempt starts, which would swap the message for a spinner and drop the
  // focus of the button.
  const [retried, setRetried] = useState<ApiError | null>(null);
  const retry = (error: ApiError) => {
    setRetried(error);
    void query.refetch().finally(() => setRetried(null));
  };

  const view = viewOf(query);
  switch (view.status) {
    case "idle":
      return idle;
    case "loading":
      return retried !== null ? (
        <ApiErrorState
          error={retried}
          onRetry={() => {}}
          retrying
          titleAs={titleAs}
          variant={variant}
        />
      ) : (
        <LoadingState
          label={view.retrying ? messages.api.stillTrying : loadingLabel}
          variant={variant}
        />
      );
    case "error": {
      const { error } = view;
      return (
        <ApiErrorState
          error={error}
          onRetry={() => retry(error)}
          titleAs={titleAs}
          variant={variant}
        />
      );
    }
    case "ready": {
      const { data, refreshError, updatedAt } = view;
      return (
        <>
          {refreshError !== null ? (
            <StaleNotice
              text={messages.api.staleSince(
                describeApiError(refreshError).title,
                clockTime(updatedAt),
              )}
              action={{
                label: messages.api.retry,
                onClick: () => retry(refreshError),
                busy: retried !== null,
                busyLabel: messages.api.retrying,
              }}
            />
          ) : null}
          {isEmpty?.(data) ? empty : children(data)}
        </>
      );
    }
  }
}
