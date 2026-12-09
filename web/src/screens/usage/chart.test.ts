import { describe, expect, it } from "vitest";
import { samples } from "../../types/generated/samples.ts";
import type { UsagePoint, UsageReport } from "../../types/index.ts";
import {
  BASELINE_Y,
  CHART_WIDTH,
  HEADROOM,
  PLOT_HEIGHT,
  chartModel,
  chartPaths,
} from "./chart.ts";

const [roundReport, tournamentReport, monthReport] =
  samples.UsageReport as UsageReport[];

function day(date: string, red: number, blue: number): UsagePoint {
  return {
    start: `${date}T00:00:00Z`,
    round_number: null,
    red_tokens: red,
    blue_tokens: blue,
  };
}

function withDays(points: UsagePoint[]): UsageReport {
  return { ...monthReport, series: { bucket: "day", bucket_ms: null, points } };
}

describe("chartModel of a round", () => {
  it("draws the running sum over the round clock, from 00:00 to its longest", () => {
    const model = chartModel(roundReport);

    expect(model.title).toBe("Tokens cumulés · manche 03");
    expect(model.axis).toEqual(["00:00", "05:00", "10:00"]);
    // A point at the opening, then one at the end of each 10 s bucket.
    expect(model.points).toHaveLength(roundReport.series.points.length + 1);
    expect(model.points[0]).toEqual({ x: 0, red: 0, blue: 0 });
    // 13 buckets of 10 s in a 10 min round.
    expect(model.points.at(-1)).toEqual({
      x: (130_000 / 600_000) * CHART_WIDTH,
      red: 3310,
      blue: 8910,
    });
    // Red's call is in the third bucket: the sum holds from there on.
    expect(model.points[3].red).toBe(3310);
    expect(model.points[2].red).toBe(0);
  });

  it("adds up to the totals of the report and says them", () => {
    const model = chartModel(roundReport);

    expect(model.red).toBe(roundReport.totals.red.total_tokens);
    expect(model.blue).toBe(roundReport.totals.blue.total_tokens);
    expect(model.empty).toBe(false);
    expect(model.summary).toBe(
      "Cumul de la manche 03 : Red 3\u202f310 tokens, Blue 8\u202f910 tokens.",
    );
  });
});

describe("chartModel of a tournament", () => {
  it("draws the tokens of each round, the rounds spread over the width", () => {
    const model = chartModel(tournamentReport);

    expect(model.title).toBe("Tokens par manche · Red AI vs Blue AI");
    expect(model.points.map((point) => point.x)).toEqual([0, 320, 640]);
    expect(model.points[1]).toEqual({ x: 320, red: 3310, blue: 24_000 });
    expect(model.axis).toEqual(["M01", "M02", "M03"]);
  });

  it("says the totals and the round that used the most", () => {
    expect(chartModel(tournamentReport).summary).toBe(
      "Sur 3 manches : Red 9\u202f930 tokens, Blue 46\u202f620 tokens. La manche 02 a le plus consommé : 27\u202f310 tokens.",
    );
  });

  it("draws a single round across the whole width", () => {
    const one: UsageReport = {
      ...tournamentReport,
      series: {
        ...tournamentReport.series,
        points: tournamentReport.series.points.slice(0, 1),
      },
    };
    const model = chartModel(one);

    expect(model.points.map((point) => point.x)).toEqual([0, CHART_WIDTH]);
    expect(model.axis).toEqual(["M01", "", ""]);
  });

  it("is titled without a tournament", () => {
    expect(chartModel({ ...tournamentReport, tournament: null }).title).toBe(
      "Tokens par manche",
    );
  });
});

describe("chartModel of a month", () => {
  it("draws the tokens of each UTC day and labels the first, middle and last", () => {
    const model = chartModel(
      withDays([
        day("2026-12-01", 10, 30),
        day("2026-12-02", 22, 72),
        day("2026-12-03", 6, 18),
        day("2026-12-04", 17, 55),
        day("2026-12-05", 24, 81),
        day("2026-12-06", 13, 40),
        day("2026-12-07", 19, 66),
      ]),
    );

    expect(model.title).toBe("Tokens par jour · décembre");
    expect(model.axis).toEqual(["1 déc.", "4 déc.", "7 déc."]);
    expect(model.summary).toBe(
      "Sur 7 jours : Red 111 tokens, Blue 362 tokens. Le 5 déc. a le plus consommé : 105 tokens.",
    );
  });

  it("is empty, and says so, when nothing was used", () => {
    const model = chartModel(monthReport);

    expect(model.empty).toBe(true);
    expect(model.summary).toBe(
      "Aucun token consommé sur cette période pour l'instant.",
    );
    expect(model.axis).toEqual(["1 déc.", "", ""]);
  });
});

describe("chartPaths", () => {
  const points = [
    { x: 0, red: 10, blue: 30 },
    { x: CHART_WIDTH, red: 20, blue: 80 },
  ];

  it("stacks Blue on Red, the tallest point under 1 / 1.15 of the plot", () => {
    const paths = chartPaths(points, 1);
    const max = 100 * HEADROOM;
    const y = (tokens: number) =>
      Number((BASELINE_Y - (tokens / max) * PLOT_HEIGHT).toFixed(1));

    expect(paths.redLine).toBe(`M0 ${y(10)} L640 ${y(20)}`);
    expect(paths.blueLine).toBe(`M0 ${y(40)} L640 ${y(100)}`);
    expect(paths.blueArea).toBe(`${paths.blueLine} L640 219 L0 219 Z`);
    expect(paths.redArea).toBe(`${paths.redLine} L640 219 L0 219 Z`);
  });

  it("grows from the baseline with the count-up", () => {
    expect(chartPaths(points, 0).blueLine).toBe("M0 219 L640 219");
  });

  it("stays on the baseline without tokens", () => {
    expect(chartPaths([{ x: 0, red: 0, blue: 0 }], 1).redLine).toBe("M0 219");
  });
});
