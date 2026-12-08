import type { ReactNode } from "react";
import { messages } from "../i18n/index.ts";
import { ErrorState } from "../ui/ErrorState.tsx";
import type { StateTitleElement, StateVariant } from "../ui/stateProps.ts";
import { describeApiError, type ApiAction } from "./describeError.ts";
import type { ApiError } from "./error.ts";

interface ApiErrorStateProps {
  error: ApiError;
  /**
   * `write` for a request that changes something (creating a tournament): a
   * failure without a usable answer is then worded as "it may have gone
   * through", and no retry button is offered.
   */
  action?: ApiAction;
  /**
   * Sends the request again. The button shows only for a read that another
   * attempt can fix, never for "does not exist" or "refused".
   */
  onRetry?: () => void;
  /** The retry is under way. */
  retrying?: boolean;
  /** Other ways out: links or buttons. */
  children?: ReactNode;
  titleAs?: StateTitleElement;
  variant?: StateVariant;
  className?: string;
}

/**
 * A failure of the API, said the same way everywhere. `QueryView` renders
 * it for a query; use it directly for the error of a mutation:
 *
 * ```tsx
 * {create.error ? (
 *   <ApiErrorState error={create.error} action="write" variant="inline" />
 * ) : null}
 * ```
 */
export function ApiErrorState({
  error,
  action = "read",
  onRetry,
  retrying = false,
  children,
  titleAs,
  variant,
  className,
}: ApiErrorStateProps) {
  const { title, text, quote, details, canRetry } = describeApiError(
    error,
    action,
  );
  return (
    <ErrorState
      title={title}
      text={text}
      quote={quote}
      details={details}
      action={
        onRetry && canRetry
          ? {
              label: messages.api.retry,
              onClick: onRetry,
              busy: retrying,
              busyLabel: messages.api.retrying,
            }
          : undefined
      }
      titleAs={titleAs}
      variant={variant}
      className={className}
    >
      {children}
    </ErrorState>
  );
}
