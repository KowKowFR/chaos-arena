// Props shared by the loading, empty and error states.

/**
 * Where a state block sits: `panel` is a block of its own, on the card
 * surface; `inline` goes inside a card that already has one.
 */
export type StateVariant = "panel" | "inline";

/**
 * Element of the title. A heading one level under the screen title by
 * default; `h3` under a card title; `p` where a heading would be one too
 * many.
 */
export type StateTitleElement = "h2" | "h3" | "p";

/** The button of a state block. */
export type StateAction = {
  label: string;
  onClick: () => void;
  /**
   * The action is under way: the button stays in place and keeps the focus,
   * says `busyLabel` and ignores clicks.
   */
  busy?: boolean;
  busyLabel?: string;
};
