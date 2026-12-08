import { act, render, screen, within } from "@testing-library/react";
import { Profiler } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../../live/fakeEventSource.ts";
import {
  ROUND_7,
  attack,
  event,
  opened,
  score,
  slo,
  text,
  toolCall,
  toolResult,
  usage,
} from "../../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../../live/index.ts";
import { initialLiveState } from "../../../live/store.ts";
import { renderApp } from "../../../test/renderApp.tsx";
import { samples } from "../../../types/generated/samples.ts";
import { playSampleMatch } from "../demo/playSampleMatch.ts";
import { UsageCard } from "./UsageCard.tsx";
import styles from "./UsageCard.module.css";

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

const card = () => within(screen.getByRole("region", { name: "Claude usage" }));
/** The figure next to `label` in a row of the card. */
const figure = (label: string) =>
  card().getByText(label).nextElementSibling as HTMLElement;
/** The value of the mini stat named `label`. */
const stat = (label: string | RegExp) =>
  card().getByText(label, { selector: "dt" }).nextElementSibling as HTMLElement;
const bar = (className: string) =>
  document.querySelector(`.${className}`) as HTMLElement | null;

beforeEach(() => {
  vi.useFakeTimers();
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("UsageCard, before there is anything to count", () => {
  it("shows dashes and says there is no round", () => {
    render(<UsageCard />);

    expect(figure("Tokens this round")).toHaveTextContent("–");
    expect(card().getByText("No round in progress.")).toBeInTheDocument();
    expect(stat("This round")).toHaveTextContent("–");
    expect(stat("Tournament")).toHaveTextContent("–");
    expect(stat("LLM calls")).toHaveTextContent("–");
    expect(card().queryByText("Sample data")).not.toBeInTheDocument();
  });

  it("counts zero before the first model call of a round", () => {
    render(<UsageCard />);

    receive(opened(1));

    expect(figure("Tokens this round")).toHaveTextContent(/^0$/);
    expect(card().getByText("No model call yet in this round.")).toBeVisible();
    expect(stat("This round")).toHaveTextContent("$0.00");
    expect(stat("LLM calls")).toHaveTextContent(/^0$/);
    expect(bar(styles.red)?.style.width).toBe("0%");
    expect(bar(styles.blue)?.style.width).toBe("0%");
  });
});

describe("UsageCard, the tokens of the round", () => {
  it("adds up input, output and cache tokens, and splits them between Red and Blue", () => {
    render(<UsageCard />);

    // Each call of the fixtures: 1,000 in, 100 out, 10 written to the
    // cache and 500 read from it: 1,610 tokens.
    receive(opened(1), usage(2, "red"), usage(3, "blue"), usage(4, "blue"));

    expect(figure("Tokens this round")).toHaveTextContent("4,830");
    expect(figure("Tokens this round")).toHaveClass("tabular-nums");
    expect(card().getByText("Red 33%")).toBeInTheDocument();
    expect(card().getByText("Blue 67%")).toBeInTheDocument();
    expect(bar(styles.red)?.style.width).toBe("33.3%");
    expect(bar(styles.blue)?.style.width).toBe("66.7%");
    expect(
      card().getByText(
        "Costs are the agents' own estimates, not an invoice. Tokens count input, output, cache writes and cache reads.",
      ),
    ).toBeInTheDocument();
  });

  it("says which side made no model call", () => {
    render(<UsageCard />);

    receive(opened(1), usage(2, "blue"));

    expect(card().getByText("Red: no model call")).toBeInTheDocument();
    expect(card().getByText("Blue 100%")).toBeInTheDocument();
    expect(bar(styles.red)?.style.width).toBe("0%");
    expect(bar(styles.blue)?.style.width).toBe("100%");
  });

  it("follows the stream into the next round", () => {
    render(<UsageCard />);
    receive(opened(1), usage(2, "red"), usage(3, "blue"));

    receive(
      event(
        4,
        {
          type: "round.opened",
          data: {
            id: "round-8",
            tournament_id: "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
            number: 8,
            phase: "open",
            score: { red: 0, blue: 0 },
            winner: null,
            opened_at: "2026-12-07T14:46:00.000Z",
            finished_at: null,
          },
        },
        { roundId: "round-8" },
      ),
    );

    expect(figure("Tokens this round")).toHaveTextContent(/^0$/);
    expect(stat("This round")).toHaveTextContent("$0.00");
    expect(stat("2 rounds seen")).toHaveTextContent("$0.01");
  });
});

describe("UsageCard, the mini stats", () => {
  it("shows the estimated cost of the round, of the rounds seen, and the number of calls", () => {
    render(<UsageCard />);

    // $0.005 per call of the fixtures.
    receive(opened(1), usage(2, "red"), usage(3, "blue"), usage(4, "blue"));

    expect(stat("This round")).toHaveTextContent("$0.02");
    expect(stat("LLM calls")).toHaveTextContent(/^3$/);
    for (const value of card().getAllByRole("definition")) {
      expect(value).toHaveClass("tabular-nums");
    }
    expect(card().getByText("Estimate")).toBeInTheDocument();
  });

  it("does not pass the rounds it has seen for the tournament", () => {
    render(<UsageCard />);

    // The stream was joined at round 7: rounds 1 to 6 were not received.
    receive(opened(1), usage(2, "red"));

    expect(card().queryByText("Tournament")).not.toBeInTheDocument();
    expect(stat("1 round seen")).toHaveTextContent("$0.01");
    expect(
      card().getByText(
        "No tournament total here: only the round this page received is counted.",
      ),
    ).toBeInTheDocument();
  });

  it("names the tile after the tournament when every round of it was received", () => {
    render(<UsageCard />);

    receive(opened(1, ROUND_7, 1), usage(2, "red"));

    expect(stat("Tournament")).toHaveTextContent("$0.01");
    expect(card().queryByText(/No tournament total/)).not.toBeInTheDocument();
  });

  it("says when part of the round was not received", () => {
    render(<UsageCard />);

    // Positions 2 to 4 were lost.
    receive(opened(1), usage(5, "red"));

    expect(
      card().getByText(
        "Part of this round was not received: its numbers may be short.",
      ),
    ).toBeInTheDocument();
  });

  it("says when the connection is lost, and keeps the last totals", () => {
    render(<UsageCard />);
    act(() => FakeEventSource.latest.open());
    receive(opened(1), usage(2, "red"));

    act(() => FakeEventSource.latest.drop());

    expect(
      card().getByText(
        "No connection to the referee: these are the last totals received.",
      ),
    ).toBeInTheDocument();
    expect(figure("Tokens this round")).toHaveTextContent("1,610");
  });

  it("renders for usage, and not for the events it does not show", () => {
    const commits = vi.fn();
    render(
      <Profiler id="usage" onRender={commits}>
        <UsageCard />
      </Profiler>,
    );
    receive(opened(1));
    const before = commits.mock.calls.length;

    receive(text(2, "blue", "The p95 "), slo(3, 660), score(4, 20, 558));
    receive(attack(5), toolCall(6, "call-6"), toolResult(7, "call-6"));
    expect(commits.mock.calls.length).toBe(before);

    receive(usage(8, "blue"));
    expect(commits.mock.calls.length).toBe(before + 1);
  });
});

describe("UsageCard, the monthly credits", () => {
  it("are not shown: the live stream does not carry them", () => {
    render(<UsageCard />);
    receive(opened(1), usage(2, "red"));

    expect(figure("API credits this month")).toHaveTextContent("not available");
    expect(
      card().getByText(
        "Monthly credits are reported by the usage API, not by the live stream.",
      ),
    ).toBeInTheDocument();
    expect(bar(styles.credits)).toBeNull();
    expect(
      screen.getByRole("region", { name: "Claude usage" }),
    ).not.toHaveTextContent("$100");
  });

  it("show the amount used against the monthly allowance when they are given", () => {
    render(
      <UsageCard
        credits={{
          used_micro_usd: 23_400_000,
          included_micro_usd: 100_000_000,
        }}
      />,
    );

    expect(figure("API credits this month")).toHaveTextContent("$23.40 / $100");
    expect(bar(styles.credits)?.style.width).toBe("23.4%");
  });

  it("take the budget of the usage API as it is served", () => {
    // `budget` of GET /api/usage, from the samples of the Rust serializer.
    const [budget] = samples.CreditBudget;

    render(<UsageCard credits={budget} />);

    expect(figure("API credits this month")).toHaveTextContent("$0.31 / $100");
    expect(bar(styles.credits)?.style.width).toBe("0.3%");
  });

  it("show the amount used alone when the allowance is not known", () => {
    render(
      <UsageCard
        credits={{ used_micro_usd: 5_000_000, included_micro_usd: null }}
      />,
    );

    expect(figure("API credits this month")).toHaveTextContent("$5.00 used");
    expect(
      card().getByText("The monthly allowance is not known to the referee."),
    ).toBeInTheDocument();
    expect(bar(styles.credits)).toBeNull();
  });
});

describe("UsageCard, the sample round", () => {
  it("shows the sample round and the credits of the mockup under the Sample data badge", () => {
    vi.setSystemTime(Date.UTC(2026, 11, 7, 14, 45, 0));
    render(<UsageCard />);
    const stop = playSampleMatch(liveStore);

    act(() => {
      vi.advanceTimersByTime(60_000);
    });

    const badge = card().getByText("Sample data");
    expect(badge.className).toMatch(/amber/);
    expect(figure("API credits this month")).toHaveTextContent(
      /^\$23\.\d\d \/ \$100$/,
    );
    expect(stat("LLM calls")).not.toHaveTextContent(/^0$/);

    act(() => stop());
    expect(card().queryByText("Sample data")).not.toBeInTheDocument();
    expect(figure("API credits this month")).toHaveTextContent("not available");
  });
});

describe("UsageCard and LatencyChart, on the Live screen", () => {
  it("make no request of their own: the live stream is the only source", async () => {
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    vi.useRealTimers();
    renderApp("/live");
    await screen.findByRole("heading", { level: 1, name: "Live" });
    await act(async () => {});

    receive(opened(1), usage(2, "red"), slo(3, 660));

    expect(figure("Tokens this round")).toHaveTextContent("1,610");
    expect(
      screen.getByRole("img", {
        name: "p95 latency of the gateway over the round",
      }),
    ).toHaveAccessibleDescription(
      expect.stringContaining("Latest p95: 660 ms."),
    );
    expect(fetch).not.toHaveBeenCalled();
    expect(FakeEventSource.instances.map((source) => source.url)).toEqual([
      "/api/live",
    ]);
  });
});
