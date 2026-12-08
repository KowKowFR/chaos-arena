import type { UseQueryResult } from "@tanstack/react-query";
import { useState } from "react";
import type { ApiError } from "../../api/index.ts";
import type { UsagePeriod, UsageReport } from "../../types/index.ts";

type Shown = { period: UsagePeriod; data: UsageReport; updatedAt: number };

/**
 * `query`, except while a new scope of the same period loads: the report
 * shown last for that period stays on screen until the new one arrives.
 *
 * The scope of a period changes when the live stream names the round or
 * the tournament (the screen asked for the referee's latest until then,
 * which is usually the same one) and when a new round or tournament
 * starts. Neither is a reason to blank the screen for the time of a
 * request. Changing the period is: the previous numbers would not be those
 * of the period selected, so the loading state shows.
 *
 * A failure of the new request is shown as it is, not hidden behind the
 * previous report.
 */
export function useShownReport(
  query: UseQueryResult<UsageReport, ApiError>,
  period: UsagePeriod,
): UseQueryResult<UsageReport, ApiError> {
  const [shown, setShown] = useState<Shown | null>(null);
  const { data, dataUpdatedAt } = query;
  if (
    data !== undefined &&
    (shown === null ||
      shown.data !== data ||
      shown.period !== period ||
      shown.updatedAt !== dataUpdatedAt)
  ) {
    setShown({ period, data, updatedAt: dataUpdatedAt });
  }
  if (
    data === undefined &&
    query.error === null &&
    shown !== null &&
    shown.period === period
  ) {
    // What TanStack Query returns for placeholder data: a success that says
    // it is not the answer to the current request.
    return {
      ...query,
      data: shown.data,
      dataUpdatedAt: shown.updatedAt,
      error: null,
      isError: false,
      isPending: false,
      isLoading: false,
      isLoadingError: false,
      isRefetchError: false,
      isSuccess: true,
      isPlaceholderData: true,
      status: "success",
    };
  }
  return query;
}
