import { messages } from "../i18n/index.ts";
import type { ApiError } from "./error.ts";

/**
 * What the failed request was doing: a `read` can be sent again at will; a
 * `write` (creating a tournament) may have taken effect even though no
 * usable answer came back.
 */
export type ApiAction = "read" | "write";

export type ApiErrorDescription = {
  title: string;
  text: string;
  /** What the referee said, when it explained itself. */
  quote: string | null;
  /** The request that failed and what came back, in one line. */
  details: string[];
  /** Whether sending the same request again can give another answer. */
  canRetry: boolean;
};

type Wording = { title: string; text: string };

function wording(error: ApiError, action: ApiAction): Wording {
  const { errors, codes, unknownOutcome } = messages.api;
  const noUsableAnswer =
    error.kind === "unreachable" ||
    error.kind === "timeout" ||
    error.kind === "invalid_response";
  if (action === "write" && noUsableAnswer) {
    return unknownOutcome;
  }
  if (error.code !== null && Object.hasOwn(codes, error.code)) {
    return codes[error.code as keyof typeof codes];
  }
  return errors[error.kind];
}

/** `GET /api/models · HTTP 502 · no error body from the referee` */
function requestLine(error: ApiError): string {
  return [
    `${error.method} ${error.path}`,
    error.status === null ? null : `HTTP ${error.status}`,
    error.code,
    error.detail,
  ]
    .filter((part) => part !== null)
    .join(" · ");
}

/**
 * The words for a failure: the single place where an {@link ApiError}
 * becomes text, so every screen says the same thing in the same situation.
 *
 * - "The referee is not reachable" (`unreachable`, `timeout`), "this does
 *   not exist" (`not_found`) and "the request was refused" (`rejected`) are
 *   told apart, and so are a failure of the referee itself (`server`) and an
 *   answer that is not the referee's (`invalid_response`).
 * - A few codes have words of their own (`tournament_running`, ...). A code
 *   this build does not know gets the words of its kind, which follows from
 *   the HTTP status.
 * - The referee's own message is quoted as it came.
 */
export function describeApiError(
  error: ApiError,
  action: ApiAction = "read",
): ApiErrorDescription {
  return {
    ...wording(error, action),
    quote: error.refereeMessage
      ? messages.api.refereeSaid(error.refereeMessage)
      : null,
    details: [requestLine(error)],
    canRetry:
      action === "read" &&
      (error.isTransient || error.kind === "invalid_response"),
  };
}
