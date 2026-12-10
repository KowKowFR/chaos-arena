import { Component, type ReactNode } from "react";
import { isLoadError } from "./loadError.ts";

interface FightBoundaryProps {
  /** Shown in place of `children` once they failed. */
  fallback: (reason: "load" | "draw") => ReactNode;
  children: ReactNode;
}

interface FightBoundaryState {
  failed: "load" | "draw" | null;
}

/**
 * Keeps a failure of the 3D fight inside its frame, says why in the
 * console, and shows `fallback` instead: the illustration.
 */
export class FightBoundary extends Component<
  FightBoundaryProps,
  FightBoundaryState
> {
  state: FightBoundaryState = { failed: null };

  static getDerivedStateFromError(error: unknown): FightBoundaryState {
    return { failed: isLoadError(error) ? "load" : "draw" };
  }

  componentDidCatch(error: unknown): void {
    console.warn("[fight] 3D off: the scene failed.", error);
  }

  render() {
    return this.state.failed === null
      ? this.props.children
      : this.props.fallback(this.state.failed);
  }
}
