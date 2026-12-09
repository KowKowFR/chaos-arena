import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { apiWrapper } from "../test/renderApp.tsx";
import { samples } from "../types/generated/samples.ts";
import type { ModelCatalogue } from "../types/index.ts";
import { messages } from "../i18n/index.ts";
import { ApiProvider } from "./ApiProvider.tsx";
import { createApiQueryClient } from "./client.ts";
import { answer, fakeApi, type FakeApi } from "./fakeApi.ts";
import { apiKeys } from "./keys.ts";
import { useModels, useTournamentResults } from "./queries.ts";
import { QueryView } from "./QueryView.tsx";
import { clockTime } from "./view.ts";

const catalogue = samples.ModelCatalogue[0];
const noModels = { ...catalogue, models: [] } as unknown as ModelCatalogue;

function Models() {
  const models = useModels();
  return (
    <QueryView
      query={models}
      loadingLabel="Loading the models…"
      isEmpty={(data) => data.models.length === 0}
      empty={<p>No model offered</p>}
    >
      {(data) => <p>{data.models.length} models</p>}
    </QueryView>
  );
}

function renderModels(api: FakeApi) {
  const { queryClient, wrapper } = apiWrapper(api);
  render(<Models />, { wrapper });
  return queryClient;
}

afterEach(() => {
  vi.useRealTimers();
});

describe("QueryView", () => {
  it("says what is loading while the first answer is awaited", () => {
    renderModels(fakeApi({ models: answer.pending() }));

    expect(screen.getByRole("status")).toHaveTextContent("Loading the models…");
  });

  it("says that the referee is not answering once an attempt failed", async () => {
    vi.useFakeTimers();
    const api = fakeApi({ models: answer.unreachable() });
    const queryClient = createApiQueryClient({ fetch: api.fetch });
    render(<Models />, {
      wrapper: ({ children }: { children: ReactNode }) => (
        <ApiProvider client={queryClient}>{children}</ApiProvider>
      ),
    });

    await vi.advanceTimersByTimeAsync(0);

    expect(screen.getByRole("status")).toHaveTextContent(
      "L'arbitre ne répond pas. Nouvelle tentative…",
    );
  });

  it("shows the data once it arrives", async () => {
    renderModels(fakeApi({ models: answer.json(catalogue) }));

    expect(
      await screen.findByText(`${catalogue.models.length} models`),
    ).toBeInTheDocument();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });

  it("shows the empty state when the data holds nothing", async () => {
    renderModels(fakeApi({ models: answer.json(noModels) }));

    expect(await screen.findByText("No model offered")).toBeInTheDocument();
  });

  it("shows what the screen shows without a selection while idle", () => {
    const api = fakeApi();
    function Results() {
      return (
        <QueryView
          query={useTournamentResults(undefined)}
          idle={<p>Pick a tournament</p>}
        >
          {() => <p>results</p>}
        </QueryView>
      );
    }
    render(<Results />, apiWrapper(api));

    expect(screen.getByText("Pick a tournament")).toBeInTheDocument();
    expect(api.requests).toEqual([]);
  });
});

describe("QueryView, when the request fails", () => {
  it("says the referee is not reachable, how the request failed, and offers to retry", async () => {
    renderModels(fakeApi({ models: answer.unreachable() }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("L'arbitre est injoignable");
    expect(alert).toHaveTextContent("Vérifiez que l'arbitre tourne");
    expect(
      screen.getByText(
        "GET /api/models · HTTP 502 · no error body from the referee",
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Réessayer" }),
    ).toBeInTheDocument();
  });

  it("offers no retry for what does not exist", async () => {
    renderModels(fakeApi({ models: answer.refereeError("not_found") }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Introuvable");
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("quotes the referee when it refuses", async () => {
    renderModels(
      fakeApi({
        models: answer.refereeError("invalid_request", {
          message: "the query string cannot be read",
        }),
      }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("L'arbitre a refusé la requête");
    expect(alert).toHaveTextContent(
      "L'arbitre indique : the query string cannot be read",
    );
  });

  it("keeps the message and the focus on the button while the retry runs", async () => {
    const comeback = answer.held();
    const api = fakeApi({
      models: [
        answer.unreachable(),
        answer.unreachable(),
        answer.unreachable(),
        comeback,
      ],
    });
    renderModels(api);
    const button = await screen.findByRole("button", { name: "Réessayer" });

    await userEvent.click(button);

    expect(button).toHaveFocus();
    expect(button).toHaveAccessibleName("Nouvelle tentative…");
    expect(button).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("alert")).toHaveTextContent(
      "L'arbitre est injoignable",
    );
    expect(api.requests).toHaveLength(4);

    comeback.release(answer.json(catalogue));

    expect(
      await screen.findByText(`${catalogue.models.length} models`),
    ).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("shows the new failure when the retry fails too", async () => {
    const api = fakeApi({
      models: [
        answer.unreachable(),
        answer.unreachable(),
        answer.unreachable(),
        answer.refereeError("internal"),
      ],
    });
    renderModels(api);

    await userEvent.click(
      await screen.findByRole("button", { name: "Réessayer" }),
    );

    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent("L'arbitre a échoué"),
    );
    expect(
      screen.getByRole("button", { name: "Réessayer" }),
    ).not.toHaveAttribute("aria-disabled");
  });
});

describe("QueryView, when a refresh fails", () => {
  it("keeps the data, says since when it is old, and recovers on retry", async () => {
    const api = fakeApi({
      models: [
        answer.json(catalogue),
        answer.unreachable(),
        answer.unreachable(),
        answer.unreachable(),
        answer.json(catalogue),
      ],
    });
    const queryClient = renderModels(api);
    const data = await screen.findByText(`${catalogue.models.length} models`);
    const loadedAt =
      queryClient.getQueryState(apiKeys.models())?.dataUpdatedAt ?? 0;

    await queryClient.refetchQueries({ queryKey: apiKeys.models() });

    const notice = await screen.findByRole("status");
    expect(notice).toHaveTextContent(
      messages.api.staleSince(
        messages.api.errors.unreachable.title,
        clockTime(loadedAt),
      ),
    );
    expect(data).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    await userEvent.click(
      within(notice.parentElement!).getByRole("button", { name: "Réessayer" }),
    );

    await waitFor(() =>
      expect(screen.queryByRole("status")).not.toBeInTheDocument(),
    );
    expect(data).toBeInTheDocument();
  });
});

describe("clockTime", () => {
  it("writes the local time on 24 hours", () => {
    expect(clockTime(new Date(2026, 11, 7, 9, 5).getTime())).toBe("09:05");
    expect(clockTime(new Date(2026, 11, 7, 23, 59).getTime())).toBe("23:59");
  });
});
