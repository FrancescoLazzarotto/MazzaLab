import { describe, expect, it } from "vitest";
import { MAX_EQ_BANDS, moved, newBand, newEffect, patched, without } from "./effects";

describe("effect lists", () => {
  it("moves an item and stops at the ends", () => {
    expect(moved(["a", "b", "c"], 0, 1)).toEqual(["b", "a", "c"]);
    expect(moved(["a", "b", "c"], 2, -1)).toEqual(["a", "c", "b"]);
    expect(moved(["a", "b", "c"], 0, -1)).toEqual(["a", "b", "c"]);
    expect(moved(["a", "b", "c"], 2, 5)).toEqual(["a", "b", "c"]);
  });
  it("removes and patches one item without touching the others", () => {
    expect(without([1, 2, 3], 1)).toEqual([1, 3]);
    const list = [{ n: 1 }, { n: 2 }];
    const next = patched(list, 1, { n: 9 });
    expect(next).toEqual([{ n: 1 }, { n: 9 }]);
    expect(list[1].n).toBe(2);
  });
  it("starts every kind of effect with something that does no harm", () => {
    expect(newEffect("limiter")).toMatchObject({ type: "limiter", ceiling_db: -1 });
    expect(newEffect("eq")).toMatchObject({ type: "eq", bypass: false });
    expect(newEffect("delay")).toMatchObject({ feedback: 0.3 });
  });
  it("puts a new EQ band an octave over the last, within the audible range", () => {
    expect(newBand([{ frequency: 1000 }]).frequency).toBe(2000);
    expect(newBand([{ frequency: 12000 }]).frequency).toBe(16000);
    expect(MAX_EQ_BANDS).toBe(8);
  });
});
