import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// Vitest globals are disabled, so Testing Library cannot register its own
// cleanup hook: unmount rendered trees after every test here.
afterEach(() => {
  cleanup();
});
