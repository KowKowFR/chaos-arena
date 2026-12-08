// Icons of the Replay screen, from design/reference/05-replay.dc.html.
// Drawn in the current text color, with round caps (design/DESIGN.md §4).
// Decorative: the button or the heading around each names it.

const stroked = {
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  strokeLinecap: "round",
  strokeLinejoin: "round",
  "aria-hidden": true,
} as const;

const filled = {
  width: 16,
  height: 16,
  viewBox: "0 0 24 24",
  fill: "currentColor",
  "aria-hidden": true,
} as const;

/** The chevron of the back link: 14 px, 2 px stroke. */
export function BackIcon() {
  return (
    <svg {...stroked} width={14} height={14} strokeWidth={2}>
      <path d="M15 18l-6-6 6-6" />
    </svg>
  );
}

export function PreviousIcon() {
  return (
    <svg {...stroked} width={16} height={16} strokeWidth={2}>
      <path d="M15 18l-6-6 6-6" />
    </svg>
  );
}

export function NextIcon() {
  return (
    <svg {...stroked} width={16} height={16} strokeWidth={2}>
      <path d="M9 18l6-6-6-6" />
    </svg>
  );
}

export function PlayIcon() {
  return (
    <svg {...filled}>
      <path d="M8 5l11 7-11 7z" />
    </svg>
  );
}

export function PauseIcon() {
  return (
    <svg {...filled}>
      <rect x="6" y="5" width="4" height="14" rx="1" />
      <rect x="14" y="5" width="4" height="14" rx="1" />
    </svg>
  );
}

/** The bulb of the analysis card: 16 px, 1.8 px stroke. */
export function BulbIcon({ className }: { className?: string }) {
  return (
    <svg
      {...stroked}
      width={16}
      height={16}
      strokeWidth={1.8}
      className={className}
    >
      <path d="M9 18h6M10 22h4M12 2a7 7 0 00-4 12.7V17h8v-2.3A7 7 0 0012 2z" />
    </svg>
  );
}
