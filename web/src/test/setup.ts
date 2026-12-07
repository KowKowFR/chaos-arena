import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// Vitest globals are disabled, so Testing Library cannot register its own
// cleanup hook: unmount rendered trees after every test here.
afterEach(() => {
  cleanup();
});

// jsdom does not implement scrolling, and the router resets the scroll
// position on every navigation. Spy on it in a test to assert the reset.
window.scrollTo = () => {};
