import { notifyManager, type QueryClient } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import type { ReactNode } from "react";
import { createMemoryRouter } from "react-router";
import { RouterProvider } from "react-router/dom";
import { ApiProvider } from "../api/ApiProvider.tsx";
import { createApiQueryClient } from "../api/client.ts";
import { fakeApi, type FakeApi } from "../api/fakeApi.ts";
import { routes } from "../routing/routes.tsx";

// TanStack Query tells components about a change with `setTimeout(0)`, which
// fake timers stretch to 4 ms once timers nest (the HTML clamping rule): a
// test that runs the clock would see each answer late. Microtasks are not
// faked, so with them a component sees an answer as soon as it arrives.
notifyManager.setScheduler(queueMicrotask);

/**
 * A query client for one test: requests go to `api`, retries follow the
 * policy of the app without waiting between attempts, and nothing is shared
 * with another test.
 */
function createTestQueryClient(api: FakeApi): QueryClient {
  return createApiQueryClient({
    fetch: api.fetch,
    retryDelay: () => 0,
    gcTime: Infinity,
  });
}

/**
 * Renders the whole app (real routes, layouts and screens) at `path`, with an
 * in-memory history. Screens load on demand: wait for their content with the
 * `findBy*` queries. Returns the router, to read `router.state.location` or
 * to navigate from the test.
 *
 * Requests to the referee's API go to `api` (`src/api/fakeApi.ts`), on a
 * query client of their own: without `api`, every request is answered
 * `404 not_found`.
 */
export function renderApp(
  path = "/",
  { api = fakeApi() }: { api?: FakeApi } = {},
) {
  const queryClient = createTestQueryClient(api);
  const router = createMemoryRouter(routes, { initialEntries: [path] });
  render(
    <ApiProvider client={queryClient}>
      <RouterProvider router={router} />
    </ApiProvider>,
  );
  return router;
}

/**
 * The provider of the API layer on a new query client whose requests go to
 * `api`, for a component or a hook tested on its own:
 *
 * ```tsx
 * const { wrapper } = apiWrapper(fakeApi({ models: answer.json(sample) }));
 * render(<ModelList />, { wrapper });
 * renderHook(() => useModels(), { wrapper });
 * ```
 */
export function apiWrapper(api: FakeApi = fakeApi()) {
  const queryClient = createTestQueryClient(api);
  function wrapper({ children }: { children: ReactNode }) {
    return <ApiProvider client={queryClient}>{children}</ApiProvider>;
  }
  return { queryClient, wrapper };
}
