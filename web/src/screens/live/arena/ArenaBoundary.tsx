import { Component, type ReactNode } from "react";

interface ArenaBoundaryProps {
  /** Shown in place of `children` once they failed. */
  fallback: ReactNode;
  children: ReactNode;
}

interface ArenaBoundaryState {
  failed: boolean;
}

/**
 * Keeps a failure of the 3D scene inside the arena: the chunk that did not
 * load, a WebGL context that could not be created, an error while drawing.
 * The arena then shows `fallback`, the still picture, and the rest of the
 * Live screen goes on.
 */
export class ArenaBoundary extends Component<
  ArenaBoundaryProps,
  ArenaBoundaryState
> {
  state: ArenaBoundaryState = { failed: false };

  static getDerivedStateFromError(): ArenaBoundaryState {
    return { failed: true };
  }

  render() {
    return this.state.failed ? this.props.fallback : this.props.children;
  }
}
