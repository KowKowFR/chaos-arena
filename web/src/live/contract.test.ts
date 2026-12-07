import { describe, expect, it } from "vitest";
import { samples } from "../types/generated/samples.ts";
import { LIVE_EVENT_TYPES, liveStreamUrl, parseLiveEvent } from "./contract.ts";

describe("liveStreamUrl", () => {
  it("asks for the stream without a position on a first connection", () => {
    expect(liveStreamUrl(null)).toBe("/api/live");
  });

  it("asks for what follows the last seq applied", () => {
    expect(liveStreamUrl(42)).toBe("/api/live?after=42");
    expect(liveStreamUrl(0)).toBe("/api/live?after=0");
  });

  it("accepts another path", () => {
    expect(liveStreamUrl(7, "http://referee:8080/api/live")).toBe(
      "http://referee:8080/api/live?after=7",
    );
  });
});

describe("parseLiveEvent", () => {
  it("reads every event the Rust side can write", () => {
    for (const sample of samples.Event) {
      expect(parseLiveEvent(JSON.stringify(sample))).toEqual(sample);
    }
  });

  it("keeps an event of a type this build does not know", () => {
    const raw =
      '{"seq":3,"at":"2026-12-07T14:45:08Z","round_id":"r",' +
      '"type":"round.paused","data":{}}';

    expect(parseLiveEvent(raw)).toMatchObject({ seq: 3, type: "round.paused" });
  });

  it.each([
    ["broken JSON", '{"seq":1,'],
    ["an empty message", ""],
    ["a JSON scalar", "42"],
    ["null", "null"],
    ["a missing seq", '{"at":"t","round_id":"r","type":"x","data":{}}'],
    [
      "a seq as text",
      '{"seq":"1","at":"t","round_id":"r","type":"x","data":{}}',
    ],
    [
      "a fractional seq",
      '{"seq":1.5,"at":"t","round_id":"r","type":"x","data":{}}',
    ],
    ["a missing time", '{"seq":1,"round_id":"r","type":"x","data":{}}'],
    ["a missing round", '{"seq":1,"at":"t","type":"x","data":{}}'],
    ["a missing type", '{"seq":1,"at":"t","round_id":"r","data":{}}'],
    ["a missing payload", '{"seq":1,"at":"t","round_id":"r","type":"x"}'],
    [
      "a null payload",
      '{"seq":1,"at":"t","round_id":"r","type":"x","data":null}',
    ],
  ])("rejects %s", (_name, raw) => {
    expect(parseLiveEvent(raw)).toBeNull();
  });

  it("rejects what is not text", () => {
    expect(parseLiveEvent(undefined)).toBeNull();
    expect(parseLiveEvent({ seq: 1 })).toBeNull();
  });
});

describe("LIVE_EVENT_TYPES", () => {
  it("lists exactly the types the Rust side writes", () => {
    expect([...LIVE_EVENT_TYPES].sort()).toEqual(
      samples.Event.map((sample) => sample.type).sort(),
    );
  });
});
