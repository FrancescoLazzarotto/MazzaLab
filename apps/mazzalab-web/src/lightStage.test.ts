import { describe, expect, it } from "vitest";
import type { Fixture } from "./api/types";
import { glowOf, levelMap, moveFixture, stagePosition } from "./lightStage";

const rgb: Fixture = { name: "Par", universe: 1, address: 10, parameters: ["intensity", "red", "green", "blue"] };

describe("stage view", () => {
  it("shows a dimmer by how far it is up", () => {
    const dimmer: Fixture = { name: "Lamp", address: 1 };
    expect(glowOf(dimmer, levelMap([[1, 1, 128]]))).toMatchObject({ red: 255, green: 255, blue: 255 });
    expect(glowOf(dimmer, levelMap([[1, 1, 128]])).brightness).toBeCloseTo(0.5, 2);
    expect(glowOf(dimmer, levelMap([])).brightness).toBe(0);
  });

  it("shows the colour at full and the intensity as the brightness", () => {
    const glow = glowOf(rgb, levelMap([[1, 10, 255], [1, 11, 255], [1, 12, 128]]));
    expect(glow).toMatchObject({ red: 255, green: 128, blue: 0 });
    expect(glow.brightness).toBe(1);
  });

  it("lets a colour-only fixture show its colour at the strength of its brightest channel", () => {
    const strip: Fixture = { name: "Strip", address: 1, parameters: ["red", "green", "blue"] };
    const glow = glowOf(strip, levelMap([[1, 1, 100], [1, 2, 51]]));
    expect(glow.brightness).toBeCloseTo(100 / 255, 3);
    expect(glow).toMatchObject({ red: 255, green: 130, blue: 0 });
  });

  it("puts fixtures in a row along the front until they are placed", () => {
    expect(stagePosition({ name: "A", address: 1 }, 0, 4)).toEqual({ x: 12.5, y: 90 });
    expect(stagePosition({ name: "A", address: 1, x: 30, y: 40 }, 0, 4)).toEqual({ x: 30, y: 40 });
  });

  it("moves one fixture and keeps it on the stage", () => {
    const next = moveFixture([rgb, { name: "B", address: 1 }], "B", 120.4, -3);
    expect(next[1]).toMatchObject({ x: 100, y: 0 });
    expect(next[0].x).toBeUndefined();
  });
});
