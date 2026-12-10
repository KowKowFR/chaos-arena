// Navigation icons (design/DESIGN.md §4): 16 px, 1.8 px stroke, round caps,
// drawn in the current text color. Decorative: the link label names the item.
const iconProps = {
  width: 16,
  height: 16,
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.8,
  strokeLinecap: "round",
  strokeLinejoin: "round",
  "aria-hidden": true,
} as const;

export function PlusIcon() {
  return (
    <svg {...iconProps}>
      <path d="M12 5v14M5 12h14" />
    </svg>
  );
}

export function LiveIcon() {
  return (
    <svg {...iconProps}>
      <circle cx="12" cy="12" r="3" />
      <path d="M5.6 5.6a9 9 0 000 12.8M18.4 5.6a9 9 0 010 12.8" />
    </svg>
  );
}

export function ResultsIcon() {
  return (
    <svg {...iconProps}>
      <path d="M4 20V10M10 20V4M16 20v-7M22 20H2" />
    </svg>
  );
}

export function ReplayIcon() {
  return (
    <svg {...iconProps}>
      <path d="M3 12a9 9 0 109-9 9 9 0 00-6.4 2.6L3 8" />
      <path d="M3 3v5h5" />
    </svg>
  );
}

export function UsageIcon() {
  return (
    <svg {...iconProps}>
      <path d="M12 2a10 10 0 1010 10h-10z" />
      <path d="M14 2.2A10 10 0 0121.8 10H14z" />
    </svg>
  );
}

export function HelpIcon() {
  return (
    <svg {...iconProps}>
      <circle cx="12" cy="12" r="10" />
      <path d="M9.1 9a3 3 0 015.8 1c0 2-3 3-3 3M12 17h.01" />
    </svg>
  );
}
