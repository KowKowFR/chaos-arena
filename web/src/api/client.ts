import { QueryClient } from "@tanstack/react-query";
import type { ApiError } from "./error.ts";
import { browserFetch, type Fetch } from "./http.ts";
import { retryDelayMs, shouldRetryRead } from "./policy.ts";

// Every query and mutation of the app goes through `http.ts`, which rejects
// with an `ApiError` and nothing else: `error` is typed accordingly wherever
// TanStack Query hands one out.
declare module "@tanstack/react-query" {
  interface Register {
    defaultError: ApiError;
  }
}

export type ApiQueryClientOptions = {
  /** Sends the requests. Defaults to the browser's `fetch`. */
  fetch?: Fetch;
  /** Wait before retry number `attempt`. Tests pass `() => 0`. */
  retryDelay?: (attempt: number) => number;
  /** How long an unused answer stays cached. Tests pass `Infinity`. */
  gcTime?: number;
};

const transports = new WeakMap<QueryClient, Fetch>();

/**
 * A query client with the policy of `policy.ts`. The app creates one in
 * `main.tsx`; every test gets its own from `renderApp` or `apiWrapper`, so
 * nothing is cached from one test to the next.
 */
export function createApiQueryClient({
  fetch = browserFetch,
  retryDelay = retryDelayMs,
  gcTime,
}: ApiQueryClientOptions = {}): QueryClient {
  const client = new QueryClient({
    defaultOptions: {
      queries: {
        retry: shouldRetryRead,
        retryDelay,
        gcTime,
        // A referee on `localhost` answers even when the browser thinks it is
        // offline: never wait for the network before trying.
        networkMode: "always",
        refetchOnMount: true,
        refetchOnWindowFocus: true,
        refetchOnReconnect: true,
        refetchIntervalInBackground: false,
      },
      mutations: {
        retry: false,
        networkMode: "always",
      },
    },
  });
  transports.set(client, fetch);
  return client;
}

/** How the requests of `client` are sent. */
export function transportOf(client: QueryClient): Fetch {
  return transports.get(client) ?? browserFetch;
}
