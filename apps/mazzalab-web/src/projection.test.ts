import { describe, expect, it } from "vitest";
import { FILL, MAX_BLEND, MAX_CORNER, MAX_MASKS, MAX_MASK_POINTS, MAX_PUSH, MESH_SIZE, cornersOf, meshOf, percent, restOf, tidy, withBlend, withCorner, withGamma, withGrid, withMaskCorner, withMaskPoint, withNewMask, withPush, withoutMask, withoutMaskCorner, withoutMesh } from "./projection";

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

  it("pushes a mesh point, keeps it in range and forgets a mesh that is back at rest", () => {
    expect(meshOf(undefined)).toHaveLength(MESH_SIZE * MESH_SIZE);
    const bent = withPush(undefined, 12, [40, -9999])!;
    expect(bent.mesh).toHaveLength(MESH_SIZE * MESH_SIZE);
    expect(bent.mesh![12]).toEqual([40, -MAX_PUSH]);
    expect(withPush(bent, 12, [0, 0])).toBeUndefined();
    expect(withoutMesh(bent)).toBeUndefined();
    // A mesh of the wrong size is not kept.
    expect(tidy({ mesh: [[5, 5]] })).toBeUndefined();
  });

  it("rests an even grid over the output", () => {
    expect(restOf(0)).toEqual([0, 0]);
    expect(restOf(MESH_SIZE * MESH_SIZE - 1)).toEqual([1000, 1000]);
    expect(restOf(12)).toEqual([500, 500]);
  });

  it("adds, reshapes and removes masks within limits", () => {
    let projection = withNewMask(undefined)!;
    expect(projection.masks).toHaveLength(1);
    expect(projection.masks![0]).toHaveLength(4);
    projection = withMaskPoint(projection, 0, 1, [9999, -9999])!;
    expect(projection.masks![0][1]).toEqual([MAX_CORNER, -500]);
    for (let i = 0; i < 10; i++) projection = withMaskCorner(projection, 0)!;
    expect(projection.masks![0]).toHaveLength(MAX_MASK_POINTS);
    for (let i = 0; i < 10; i++) projection = withoutMaskCorner(projection, 0, 0)!;
    expect(projection.masks![0]).toHaveLength(3);
    for (let i = 0; i < 6; i++) projection = withNewMask(projection)!;
    expect(projection.masks).toHaveLength(MAX_MASKS);
    for (let i = 0; i < MAX_MASKS; i++) projection = withoutMask(projection, 0)!;
    expect(projection).toBeUndefined();
  });
});
