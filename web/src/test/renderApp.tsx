import { render } from "@testing-library/react";
import { createMemoryRouter } from "react-router";
import { RouterProvider } from "react-router/dom";
import { routes } from "../routing/routes.tsx";

/**
 * Renders the whole app (real routes, layouts and screens) at `path`, with an
 * in-memory history. Screens load on demand: wait for their content with the
 * `findBy*` queries. Returns the router, to read `router.state.location` or
 * to navigate from the test.
 */
export function renderApp(path = "/") {
  const router = createMemoryRouter(routes, { initialEntries: [path] });
  render(<RouterProvider router={router} />);
  return router;
}
