import "@testing-library/jest-dom/vitest";
import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";

// Screens are loaded on demand: the first test that opens one waits for its
// module to be transformed and imported, which can take more than the
// default 1 s on a busy machine or a CI runner. A wait still ends as soon as
// the element shows up; only a wait that would fail anyway takes longer.
configure({ asyncUtilTimeout: 5000 });

// Vitest globals are disabled, so Testing Library cannot register its own
// cleanup hook: unmount rendered trees after every test here.
afterEach(() => {
  cleanup();
});

// jsdom does not implement scrolling, and the router resets the scroll
// position on every navigation. Spy on it in a test to assert the reset.
window.scrollTo = () => {};
