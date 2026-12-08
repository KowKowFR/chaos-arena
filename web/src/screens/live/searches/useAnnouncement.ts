import { useState } from "react";
import type { ToolCallLive } from "../../../live/index.ts";
import { announcement } from "./announce.ts";

export type Announcement = {
  /** Changes with every sentence, so that the same one can be said twice. */
  id: number;
  text: string;
};

/**
 * The latest sentence to announce for `tools`, the calls of one round as
 * the store holds them. Nothing is announced for the calls that are already
 * there when the terminal is first shown.
 */
export function useAnnouncement(tools: readonly ToolCallLive[]): Announcement {
  const [state, setState] = useState({ tools, id: 0, text: "" });
  if (state.tools !== tools) {
    const text = announcement(state.tools, tools);
    setState(
      text === "" ? { ...state, tools } : { tools, id: state.id + 1, text },
    );
  }
  return state;
}
