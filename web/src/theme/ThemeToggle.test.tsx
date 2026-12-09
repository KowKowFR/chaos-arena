import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeSystemTheme } from "../test/systemTheme.ts";
import { initTheme, THEME_STORAGE_KEY } from "./theme.ts";
import { ThemeToggle } from "./ThemeToggle.tsx";

const root = document.documentElement;

beforeEach(() => {
  window.localStorage.clear();
  root.className = "ca";
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("ThemeToggle", () => {
  it("is a button named after the dark theme, not pressed in light", () => {
    render(<ThemeToggle />);

    const toggle = screen.getByRole("button", { name: "Thème sombre" });
    expect(toggle).toHaveAttribute("type", "button");
    expect(toggle).toHaveAttribute("aria-pressed", "false");
  });

  it("is pressed when the dark theme is displayed", () => {
    root.classList.add("dark");

    render(<ThemeToggle />);

    expect(
      screen.getByRole("button", { name: "Thème sombre" }),
    ).toHaveAttribute("aria-pressed", "true");
  });

  it("flips the theme and persists the choice on each click", () => {
    render(<ThemeToggle />);
    const toggle = screen.getByRole("button", { name: "Thème sombre" });

    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    expect(root).toHaveClass("dark");
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");

    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    expect(root).not.toHaveClass("dark");
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("light");
  });

  it("follows the system preference until the user chooses", () => {
    const system = fakeSystemTheme("dark");
    const stopSync = initTheme();
    render(<ThemeToggle />);
    const toggle = screen.getByRole("button", { name: "Thème sombre" });
    expect(toggle).toHaveAttribute("aria-pressed", "true");

    act(() => system.change("light"));
    expect(toggle).toHaveAttribute("aria-pressed", "false");

    fireEvent.click(toggle);
    act(() => system.change("light"));
    expect(toggle).toHaveAttribute("aria-pressed", "true");

    stopSync();
  });

  it("labelled: names the theme the click leads to, without a pressed state", () => {
    render(<ThemeToggle labelled />);

    const toggle = screen.getByRole("button", { name: "Mode sombre" });
    expect(toggle).toHaveAttribute("type", "button");
    expect(toggle).not.toHaveAttribute("aria-pressed");

    fireEvent.click(toggle);

    expect(root).toHaveClass("dark");
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");
    expect(
      screen.getByRole("button", { name: "Mode clair" }),
    ).toBeInTheDocument();
  });
});
