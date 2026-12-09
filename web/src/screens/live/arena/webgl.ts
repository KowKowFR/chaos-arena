/**
 * Whether this browser can draw the 3D arena: WebGL, on the graphics
 * hardware. Asked before the 3D code is downloaded, so a browser without it
 * gets the still picture and never loads the scene.
 */

let known: boolean | undefined;

function probe(): boolean {
  if (
    typeof WebGL2RenderingContext === "undefined" &&
    typeof WebGLRenderingContext === "undefined"
  ) {
    return false;
  }
  try {
    const canvas = document.createElement("canvas");
    // The scene's own engine asks for the same: no software rendering.
    const attributes: WebGLContextAttributes = {
      failIfMajorPerformanceCaveat: true,
    };
    const context: WebGLRenderingContext | WebGL2RenderingContext | null =
      canvas.getContext("webgl2", attributes) ??
      canvas.getContext("webgl", attributes);
    if (context === null) {
      return false;
    }
    // Hands the probe's context back at once: browsers cap live contexts.
    context.getExtension("WEBGL_lose_context")?.loseContext();
    return true;
  } catch {
    return false;
  }
}

/** Whether WebGL is available. Probed once per page. */
export function supportsWebGL(): boolean {
  known ??= probe();
  return known;
}

/** Forgets the probe's answer. For tests. */
export function resetWebGLProbe(): void {
  known = undefined;
}
