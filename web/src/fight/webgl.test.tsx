import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { isLoadError } from "./loadError.ts";
import { FightView } from "./FightView.tsx";
import { createEngine } from "./stage.ts";
import { beatOf } from "./story.ts";
import { resetWebGLLevel, webglLevel } from "./webgl.ts";

function fakeContext() {
  return { getExtension: vi.fn(() => ({ loseContext: vi.fn() })) };
}

beforeEach(() => {
  resetWebGLLevel();
  vi.spyOn(console, "info").mockImplementation(() => {});
  vi.spyOn(console, "warn").mockImplementation(() => {});
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  resetWebGLLevel();
});

describe("webglLevel", () => {
  it("is none without WebGL, and says so in the console", () => {
    expect(webglLevel()).toBe("none");
    expect(console.warn).toHaveBeenCalledWith(
      expect.stringContaining("no WebGL"),
    );
  });

  it("is hardware when the graphics card gives a context", () => {
    vi.stubGlobal("WebGL2RenderingContext", class {});
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(
      fakeContext() as unknown as RenderingContext,
    );
    expect(webglLevel()).toBe("hardware");
  });

  it("falls back to software WebGL instead of the still picture", () => {
    vi.stubGlobal("WebGL2RenderingContext", class {});
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(((
      _kind: string,
      attributes?: WebGLContextAttributes,
    ) =>
      attributes?.failIfMajorPerformanceCaveat
        ? null
        : fakeContext()) as unknown as HTMLCanvasElement["getContext"]);
    expect(webglLevel()).toBe("software");
    expect(console.info).toHaveBeenCalledWith(
      expect.stringContaining("without the graphics card"),
    );
  });

  it("is none when every context is refused", () => {
    vi.stubGlobal("WebGL2RenderingContext", class {});
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    expect(webglLevel()).toBe("none");
  });
});

describe("createEngine", () => {
  const canvas = document.createElement("canvas");

  it("retries in software when the graphics card refuses", () => {
    const engine = {};
    const make = vi.fn((_canvas: HTMLCanvasElement, hardwareOnly: boolean) => {
      if (hardwareOnly) {
        throw new Error("major performance caveat");
      }
      return engine;
    });
    expect(createEngine(canvas, true, make as never)).toBe(engine);
    expect(make.mock.calls.map((call) => call[1])).toEqual([true, false]);
  });

  it("asks for software only when the probe said so", () => {
    const make = vi.fn(() => ({}));
    createEngine(canvas, false, make as never);
    expect(make.mock.calls.map((call) => (call as unknown[])[1])).toEqual([
      false,
    ]);
  });
});

describe("isLoadError", () => {
  it("tells a chunk that did not download from a drawing error", () => {
    expect(
      isLoadError(
        new TypeError("Failed to fetch dynamically imported module: /x.js"),
      ),
    ).toBe(true);
    expect(isLoadError(new Error("WebGL context lost"))).toBe(false);
  });
});

describe("FightView without WebGL", () => {
  it("shows the drawing and says why, never an empty frame", () => {
    render(<FightView beat={beatOf("boxing", "attack")} />);
    expect(
      screen.getByText(
        "Image fixe : ce navigateur n'a pas la 3D (WebGL désactivé).",
      ),
    ).toBeInTheDocument();
    expect(document.querySelector("svg")).not.toBeNull();
  });

  it("names Blue's armour, one piece per defence that is on", () => {
    render(
      <FightView
        beat={beatOf("boxing", "attack")}
        defences={{
          spare_copies: true,
          notify_queue: false,
          config_guard: true,
        }}
      />,
    );
    expect(
      screen.getByText(
        "Armure de Bleu : Copies de secours, Contrôle des réglages.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByText("Armure de Bleu · 2")).toBeInTheDocument();
  });

  it("shows no armour without a defence", () => {
    render(<FightView beat={beatOf("boxing", "attack")} />);
    expect(screen.queryByText(/Armure de Bleu/)).toBeNull();
  });
});
