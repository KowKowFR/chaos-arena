/**
 * What the fight can draw with: WebGL on the graphics card, WebGL drawn by
 * the processor (a browser with hardware acceleration off, a blocklisted
 * graphics card, a virtual machine, a remote desktop), or nothing.
 *
 * Unlike the arena, the fight accepts software WebGL: the scene is small,
 * and a moving picture drawn a little slower beats a still one. The answer
 * and its reason are logged once, so a still picture can be explained.
 */

export type WebGLLevel = "hardware" | "software" | "none";

let known: WebGLLevel | undefined;

function context(
  canvas: HTMLCanvasElement,
  attributes: WebGLContextAttributes,
): WebGLRenderingContext | WebGL2RenderingContext | null {
  return (
    canvas.getContext("webgl2", attributes) ??
    canvas.getContext("webgl", attributes)
  );
}

function release(
  made: WebGLRenderingContext | WebGL2RenderingContext | null,
): void {
  // Hands the probe's context back at once: browsers cap live contexts.
  made?.getExtension("WEBGL_lose_context")?.loseContext();
}

function probe(): WebGLLevel {
  if (
    typeof WebGL2RenderingContext === "undefined" &&
    typeof WebGLRenderingContext === "undefined"
  ) {
    console.warn("[fight] 3D off: this browser has no WebGL.");
    return "none";
  }
  try {
    const hardware = context(document.createElement("canvas"), {
      failIfMajorPerformanceCaveat: true,
    });
    if (hardware !== null) {
      release(hardware);
      return "hardware";
    }
    const software = context(document.createElement("canvas"), {});
    if (software !== null) {
      release(software);
      console.info(
        "[fight] 3D drawn without the graphics card (hardware acceleration is off or unavailable).",
      );
      return "software";
    }
    console.warn(
      "[fight] 3D off: the browser refused a WebGL context (disabled, or too many open).",
    );
    return "none";
  } catch (error) {
    console.warn("[fight] 3D off: creating a WebGL context failed.", error);
    return "none";
  }
}

/** What the fight can draw with. Probed once per page. */
export function webglLevel(): WebGLLevel {
  known ??= probe();
  return known;
}

/** Forgets the probe's answer. For tests. */
export function resetWebGLLevel(): void {
  known = undefined;
}
