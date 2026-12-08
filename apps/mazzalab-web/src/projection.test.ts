import { describe, expect, it } from "vitest";
import { FILL, MAX_BLEND, MAX_CORNER, cornersOf, percent, tidy, withBlend, withCorner, withGamma, withGrid } from "./projection";

describe("projection", () => {
  it("is nothing until something is changed", () => {
    expect(cornersOf(undefined)).toEqual(FILL);
    expect(tidy({})).toBeUndefined();
    expect(tidy({ corners: FILL, blend: { left: 0 }, grid: false })).toBeUndefined();
  });

  it("moves one coordinate of one corner and keeps it in range", () => {
    const pinned = withCorner(undefined, 0, 0, 25)!;
    expect(pinned.corners?.[0]).toEqual([25, 0]);
    expect(pinned.corners?.[1]).toEqual([1000, 0]);
    expect(withCorner(undefined, 2, 1, 99999)!.corners?.[2]).toEqual([1000, MAX_CORNER]);
  });

  it("goes back to nothing when the corner is put home", () => {
    const pinned = withCorner(undefined, 3, 0, 40);
    expect(withCorner(pinned, 3, 0, 0)).toBeUndefined();
  });

  it("limits a blend and keeps the gamma only if it differs", () => {
    expect(withBlend(undefined, "left", 900)!.blend?.left).toBe(MAX_BLEND);
    const blended = withBlend(undefined, "right", 100);
    expect(withGamma(blended, 220)!.blend).toEqual({ right: 100 });
    expect(withGamma(blended, 240)!.blend).toEqual({ right: 100, gamma: 240 });
    expect(withBlend(blended, "right", 0)).toBeUndefined();
  });

  it("turns the grid on and off", () => {
    expect(withGrid(undefined, true)).toEqual({ grid: true });
    expect(withGrid({ grid: true }, false)).toBeUndefined();
  });

  it("shows thousandths as percent", () => {
    expect(percent(250)).toBe(25);
    expect(percent(333)).toBe(33.3);
  });
});
