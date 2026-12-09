import { describe, expect, it } from "vitest";
import { leadMix, scoreLead } from "./lead.ts";
import {
  arenaReactions,
  arenaView,
  describeArena,
  sameView,
  type ArenaInput,
  type ArenaView,
} from "./view.ts";

/** Round 7, connected, in the calm, nobody active, 412 to 538. */
function input(overrides: Partial<ArenaInput> = {}): ArenaInput {
  return {
    live: true,
    round: "round-7",
    phase: "open",
    winner: null,
    attacked: false,
    points: { red: 412, blue: 538 },
    active: { red: false, blue: false },
    started: { red: false, blue: false },
    ...overrides,
  };
}

describe("arenaView", () => {
  it("leans the rack towards the leader of the tournament", () => {
    const view = arenaView(input());

    expect(view.leader).toBe("blue");
    expect(view.mix).toBe(leadMix(scoreLead({ red: 412, blue: 538 })));
    expect(view.points).toEqual({ red: 412, blue: 538 });
    expect(
      arenaView(input({ points: { red: 600, blue: 100 } })).mix,
    ).toBeLessThan(0);
    expect(arenaView(input({ points: null })).mix).toBe(0);
    expect(arenaView(input({ points: null })).leader).toBeNull();
  });

  it("gives each side its pose", () => {
    const view = arenaView(
      input({ phase: "attack", started: { red: true, blue: true } }),
    );
    expect(view.poses).toEqual({ red: "typing", blue: "idle" });

    const over = arenaView(input({ phase: "finished", winner: "red" }));
    expect(over.poses).toEqual({ red: "cheer", blue: "slump" });

    const busy = arenaView(input({ active: { red: false, blue: true } }));
    expect(busy.poses).toEqual({ red: "idle", blue: "typing" });
  });

  it("lights the beacon from the phase and the attack", () => {
    const health = (overrides: Partial<ArenaInput>) =>
      arenaView(input(overrides)).health;

    expect(health({ live: false })).toBe("none");
    expect(health({ round: null })).toBe("none");
    expect(health({ phase: "open" })).toBe("healthy");
    expect(health({ phase: "attack" })).toBe("healthy");
    expect(health({ phase: "attack", attacked: true })).toBe("fault");
    // The fault is active even when the attack event was lost.
    expect(health({ phase: "in_progress" })).toBe("fault");
    expect(health({ phase: "recovering", attacked: true })).toBe("recovering");
    expect(health({ phase: "finished", attacked: true })).toBe("healthy");
  });
});

describe("sameView", () => {
  it("tells views apart by anything they show", () => {
    const view = arenaView(input());

    expect(sameView(view, arenaView(input()))).toBe(true);
    expect(sameView(view, arenaView(input({ round: "round-8" })))).toBe(false);
    expect(sameView(view, arenaView(input({ phase: "attack" })))).toBe(false);
    expect(
      sameView(view, arenaView(input({ points: { red: 413, blue: 538 } }))),
    ).toBe(false);
    expect(
      sameView(view, arenaView(input({ active: { red: true, blue: false } }))),
    ).toBe(false);
  });
});

describe("arenaReactions", () => {
  const calm = arenaView(input({ phase: "attack" }));
  const hit = arenaView(input({ phase: "attack", attacked: true }));

  it("flashes when the attack lands in the round on screen", () => {
    expect(arenaReactions(calm, hit)).toEqual({
      attack: true,
      newRound: false,
    });
    expect(
      arenaReactions(calm, arenaView(input({ phase: "in_progress" }))).attack,
    ).toBe(true);
  });

  it("does not flash again while the fault lasts, nor for a page opened late", () => {
    const later = arenaView(input({ phase: "in_progress", attacked: true }));
    expect(arenaReactions(hit, later).attack).toBe(false);
    expect(arenaReactions(null, hit)).toEqual({
      attack: false,
      newRound: false,
    });
  });

  it("starts afresh when another round is on screen", () => {
    const next = arenaView(
      input({ round: "round-8", phase: "attack", attacked: true }),
    );
    expect(arenaReactions(hit, next)).toEqual({
      attack: false,
      newRound: true,
    });
  });
});

describe("describeArena", () => {
  const describe_ = (overrides: Partial<ArenaInput>) =>
    describeArena(arenaView(input(overrides)));

  it("says who leads, how the rack looks, what each side does and the beacon", () => {
    expect(describe_({ active: { red: true, blue: false } })).toBe(
      "Blue mène 538 à 412 : la baie s'allume en bleu. Red tape au clavier. Blue se repose. Le service est sain.",
    );
    expect(
      describe_({
        points: { red: 600, blue: 100 },
        phase: "in_progress",
        attacked: true,
        started: { red: true, blue: true },
      }),
    ).toBe(
      "Red mène 600 à 100 : la baie s'allume en rouge. Red se repose. Blue tape au clavier. L'attaque a porté : une panne est active.",
    );
    expect(describe_({ phase: "recovering" })).toContain(
      "La panne a été trouvée : le service se rétablit.",
    );
  });

  it("says when the round is over who cheers and who slumps", () => {
    expect(describe_({ phase: "finished", winner: "blue" })).toBe(
      "Blue mène 538 à 412 : la baie s'allume en bleu. Red s'effondre. Blue exulte. Le service est sain.",
    );
  });

  it("says when the sides are level, or have no score yet", () => {
    expect(describe_({ points: { red: 120, blue: 120 } })).toContain(
      "Égalité à 120 points : la baie est neutre.",
    );
    expect(describe_({ points: null })).toContain(
      "Pas encore de score : la baie est neutre.",
    );
  });

  it("says only that there is no round, and the score, before the first one", () => {
    const view: ArenaView = arenaView(input({ round: null, points: null }));
    expect(describeArena(view)).toBe(
      "Aucune manche en cours. Pas encore de score : la baie est neutre.",
    );
  });
});
