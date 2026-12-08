import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetWebGLProbe, supportsWebGL } from "./webgl.ts";

/** A WebGL context whose `WEBGL_lose_context` extension is watched. */
function fakeContext() {
  const loseContext = vi.fn();
  return {
    context: { getExtension: vi.fn(() => ({ loseContext })) },
    loseContext,
  };
}

beforeEach(() => {
  resetWebGLProbe();
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  resetWebGLProbe();
});

describe("supportsWebGL", () => {
  it("is false where the browser has no WebGL at all, without asking a canvas", () => {
    // jsdom defines neither WebGL constructor.
    const getContext = vi.spyOn(HTMLCanvasElement.prototype, "getContext");

    expect(supportsWebGL()).toBe(false);
    expect(getContext).not.toHaveBeenCalled();
  });

  it("is true when a canvas gives a hardware context, which it hands back", () => {
    vi.stubGlobal("WebGL2RenderingContext", class {});
    const { context, loseContext } = fakeContext();
    const getContext = vi
      .spyOn(HTMLCanvasElement.prototype, "getContext")
      .mockImplementation(() => context as never);

    expect(supportsWebGL()).toBe(true);
    expect(getContext).toHaveBeenCalledWith("webgl2", {
      failIfMajorPerformanceCaveat: true,
    });
    expect(loseContext).toHaveBeenCalledOnce();
  });

  it("falls back to WebGL 1", () => {
    vi.stubGlobal("WebGLRenderingContext", class {});
    const { context } = fakeContext();
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(((
      kind: string,
    ) => (kind === "webgl" ? context : null)) as never);

    expect(supportsWebGL()).toBe(true);
  });

  it("is false when no context can be created, or creating one throws", () => {
    vi.stubGlobal("WebGL2RenderingContext", class {});
    const getContext = vi
      .spyOn(HTMLCanvasElement.prototype, "getContext")
      .mockReturnValue(null);
    expect(supportsWebGL()).toBe(false);

    resetWebGLProbe();
    getContext.mockImplementation(() => {
      throw new Error("blocked");
    });
    expect(supportsWebGL()).toBe(false);
  });

  it("probes once per page", () => {
    vi.stubGlobal("WebGL2RenderingContext", class {});
    const { context } = fakeContext();
    const getContext = vi
      .spyOn(HTMLCanvasElement.prototype, "getContext")
      .mockImplementation(() => context as never);

    supportsWebGL();
    supportsWebGL();

    expect(getContext).toHaveBeenCalledOnce();
  });
});
