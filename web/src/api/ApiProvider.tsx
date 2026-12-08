import { QueryClientProvider, type QueryClient } from "@tanstack/react-query";
import type { ReactNode } from "react";

interface ApiProviderProps {
  /** From `createApiQueryClient`, created once, outside React. */
  client: QueryClient;
  children: ReactNode;
}

/**
 * Gives the hooks of the API layer their query client. It wraps the router
 * in `main.tsx` and in `renderApp`, so every screen is inside it.
 */
export function ApiProvider({ client, children }: ApiProviderProps) {
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}
