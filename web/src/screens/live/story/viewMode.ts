import { useSearchParams } from "react-router";

/** How much the Live screen shows: plain words, or every technical detail. */
export type ViewMode = "simple" | "technical";

/** The URL parameter that keeps the view: `?vue=technique`. */
export const VIEW_PARAM = "vue";
export const TECHNICAL_VALUE = "technique";

/** The view of the URL: simple unless it says `vue=technique`. */
export function viewOf(params: URLSearchParams): ViewMode {
  return params.get(VIEW_PARAM) === TECHNICAL_VALUE ? "technical" : "simple";
}

/** The search string of `params` in `mode`, the other parameters kept. */
export function searchFor(params: URLSearchParams, mode: ViewMode): string {
  const next = new URLSearchParams(params);
  if (mode === "technical") {
    next.set(VIEW_PARAM, TECHNICAL_VALUE);
  } else {
    next.delete(VIEW_PARAM);
  }
  const text = next.toString();
  return text === "" ? "" : `?${text}`;
}

/** The view of the screen and how to change it. */
export function useViewMode(): [ViewMode, (mode: ViewMode) => void] {
  const [params, setParams] = useSearchParams();
  return [
    viewOf(params),
    (mode) => setParams(new URLSearchParams(searchFor(params, mode))),
  ];
}

/** The anchor of a step in the technical view. */
export function stepAnchor(side: "red" | "blue", seq: number): string {
  return `step-${side}-${seq}`;
}
