import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  answer,
  fakeApi,
  stoppedByTheOperator,
  type Answer,
  type FakeApi,
} from "../../../api/fakeApi.ts";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import { TOURNAMENT, opened } from "../../../live/fixtures.ts";
import { ingest, liveStore } from "../../../live/index.ts";
import { initialLiveState } from "../../../live/store.ts";
import { renderApp } from "../../../test/renderApp.tsx";
import { samples } from "../../../types/generated/samples.ts";
import type { Tournament, UsageReport } from "../../../types/index.ts";

/** The usage report of the sample tournament, with `tournament` in it. */
function report(tournament: Partial<Tournament> = {}): UsageReport {
  const sample = samples.UsageReport.find(
    (each) => each.period === "tournament",
  );
  const copy = JSON.parse(JSON.stringify(sample)) as UsageReport;
  copy.tournament = { ...(copy.tournament as Tournament), ...tournament };
  return copy;
}

const running = report();
const finished = report({
  status: "finished",
  ended_at: "2026-12-07T15:40:00Z",
});
const stoppedByReferee = report({
  status: "stopped",
  ended_at: "2026-12-07T15:40:00Z",
  stop_reason:
    "round 4 could not start within 180 s of the end of round 3: the SLOs did not stay green for 60 s",
});
const stoppedByOperator = report({
  status: "stopped",
  ended_at: stoppedByTheOperator.ended_at,
  stop_reason: stoppedByTheOperator.stop_reason,
});

/** A referee whose latest tournament is in `reports`, one per request. */
function referee(
  reports: readonly UsageReport[],
  stop: Answer = answer.json(stoppedByTheOperator),
): FakeApi {
  return fakeApi({
    usage: reports.map((each) => answer.json(each)),
    stopTournament: stop,
  });
}

/** Opens the Live screen, connected, and waits for the latest tournament. */
async function openLive(api: FakeApi, path = "/live") {
  renderApp(path, { api });
  await screen.findByRole("heading", { level: 1, name: "Live" });
  await act(async () => {});
  act(() => FakeEventSource.latest.open());
  await waitFor(() => expect(api.requestsTo("usage")).toHaveLength(1));
  return api;
}

const stopButton = () =>
  screen.getByRole("button", { name: "Stop the tournament" });
const queryStopButton = () =>
  screen.queryByRole("button", { name: "Stop the tournament" });
const dialog = () =>
  screen.getByRole("alertdialog", { name: "Stop the tournament?" });
const status = () => within(screen.getByRole("main")).getByRole("status");

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("StopTournament, on the Live screen", () => {
  it("offers to stop the latest tournament while it runs", async () => {
    await openLive(referee([running]));

    const button = await screen.findByRole("button", {
      name: "Stop the tournament",
    });
    expect(button).toHaveAttribute("aria-expanded", "false");
    expect(button).toHaveAttribute("aria-haspopup", "dialog");
  });

  it("has nothing to stop once the tournament is over", async () => {
    await openLive(referee([finished]));
    await act(async () => {});

    expect(queryStopButton()).not.toBeInTheDocument();
  });

  it("never offers to stop anything with the sample round", async () => {
    await openLive(referee([running]), "/live?demo=1");
    await act(async () => {});

    expect(queryStopButton()).not.toBeInTheDocument();
    expect(status()).toHaveTextContent("Sample data");
  });

  it("asks for a confirmation first, which can be declined", async () => {
    const user = userEvent.setup();
    const api = await openLive(referee([running]));

    await user.click(await screen.findByRole("button", { name: /^Stop/ }));

    expect(dialog()).toHaveAccessibleDescription(
      "The round being played ends now as stopped and its fault is removed from the cluster. No other round starts, and a stopped tournament cannot be resumed.",
    );
    expect(stopButton()).toHaveAttribute("aria-expanded", "true");
    const keep = within(dialog()).getByRole("button", { name: "Keep playing" });
    expect(keep).toHaveFocus();

    await user.click(keep);
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(stopButton()).toHaveFocus();

    await user.click(stopButton());
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(stopButton()).toHaveFocus();
    expect(api.requestsTo("stopTournament")).toHaveLength(0);
  });

  it("stops the tournament once confirmed, and says so for everyone", async () => {
    const user = userEvent.setup();
    const stop = answer.held();
    const api = await openLive(referee([running, stoppedByOperator], stop));

    await user.click(await screen.findByRole("button", { name: /^Stop/ }));
    const confirm = within(dialog()).getByRole("button", { name: "Stop now" });
    await user.click(confirm);

    // Sent once, and the button waits for the answer with the focus.
    expect(api.requestsTo("stopTournament")).toEqual([
      expect.objectContaining({ method: "POST", id: TOURNAMENT }),
    ]);
    expect(confirm).toHaveTextContent("Stopping…");
    expect(confirm).toHaveAttribute("aria-disabled", "true");
    expect(confirm).toHaveFocus();
    await user.click(confirm);
    expect(api.requestsTo("stopTournament")).toHaveLength(1);

    await act(async () => stop.release(answer.json(stoppedByTheOperator)));

    const done = await screen.findByText("The tournament is stopped.");
    expect(done).toHaveFocus();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(queryStopButton()).not.toBeInTheDocument();
    expect(status()).toHaveTextContent(
      "StoppedThe tournament was stopped: stopped by the operator. No other round will start.",
    );
    // The report is asked for again, and says the same.
    await waitFor(() => expect(api.requestsTo("usage")).toHaveLength(2));
    expect(status()).toHaveTextContent("stopped by the operator");
  });

  it("says why the stop failed, and lets it be sent again", async () => {
    const user = userEvent.setup();
    const api = await openLive(
      referee(
        [running],
        answer.refereeError("tournament_not_running", {
          message:
            "tournament 0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00 is finished: every round was played",
        }),
      ),
    );

    await user.click(await screen.findByRole("button", { name: /^Stop/ }));
    await user.click(
      within(dialog()).getByRole("button", { name: "Stop now" }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("This tournament is not running");
    expect(alert).toHaveTextContent(
      "The referee says: tournament 0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00 is finished: every round was played",
    );
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(stopButton()).toHaveFocus();

    await user.click(stopButton());
    await user.click(
      within(dialog()).getByRole("button", { name: "Stop now" }),
    );
    await waitFor(() =>
      expect(api.requestsTo("stopTournament")).toHaveLength(2),
    );
  });

  it("says when the latest tournament was stopped, and why", async () => {
    await openLive(referee([stoppedByReferee]));

    await waitFor(() => expect(status()).toHaveTextContent("Stopped"));
    expect(status()).toHaveTextContent(
      "The tournament was stopped: round 4 could not start within 180 s of the end of round 3: the SLOs did not stay green for 60 s. No other round will start.",
    );
    expect(queryStopButton()).not.toBeInTheDocument();
  });

  it("asks for the latest tournament again when the stream plays another one", async () => {
    const older = report({
      id: "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d30",
      status: "finished",
      ended_at: "2026-12-07T14:30:00Z",
    });
    const api = await openLive(referee([older, running]));
    await act(async () => {});
    expect(queryStopButton()).not.toBeInTheDocument();

    // A tournament created elsewhere opens its first round.
    act(() => ingest(liveStore, [opened(1)]));

    await waitFor(() => expect(api.requestsTo("usage")).toHaveLength(2));
    expect(
      await screen.findByRole("button", { name: "Stop the tournament" }),
    ).toBeInTheDocument();
  });
});
