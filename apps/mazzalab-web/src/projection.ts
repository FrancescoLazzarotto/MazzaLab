/** How a stage is put on a projector: a corner pin, a mesh, masks, edge fades, a grid. All in thousandths. */
export type Corners = [number, number][];
export type Point = [number, number];

export interface EdgeBlend {
  left?: number;
  right?: number;
  top?: number;
  bottom?: number;
  /** In hundredths: 220 is gamma 2.2. */
  gamma?: number;
}

export interface Projection {
  corners?: Corners;
  /** MESH_SIZE x MESH_SIZE pushes from where each control point rests, row by row. */
  mesh?: Point[];
  /** Shapes of the output that stay black. */
  masks?: Point[][];
  blend?: EdgeBlend;
  grid?: boolean;
}

export const FILL: Corners = [
  [0, 0],
  [1000, 0],
  [1000, 1000],
  [0, 1000],
];
export const MIN_CORNER = -500;
export const MAX_CORNER = 1500;
export const MAX_BLEND = 500;
export const MESH_SIZE = 5;
export const MAX_PUSH = 300;
export const MAX_MASKS = 4;
export const MAX_MASK_POINTS = 8;
export const MIN_MASK_POINTS = 3;
export const DEFAULT_GAMMA = 220;

export const CORNER_NAMES = ["topLeft", "topRight", "bottomRight", "bottomLeft"] as const;
export const EDGES = ["left", "right", "top", "bottom"] as const;
export type Edge = (typeof EDGES)[number];

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

export function cornersOf(projection: Projection | undefined): Corners {
  return projection?.corners ?? FILL;
}

/** The projection with one coordinate of one corner changed, kept in range; the default projection comes back as `undefined`. */
export function withCorner(projection: Projection | undefined, corner: number, axis: 0 | 1, thousandths: number): Projection | undefined {
  const corners = cornersOf(projection).map((point) => [...point] as [number, number]);
  corners[corner][axis] = clamp(Math.round(thousandths), MIN_CORNER, MAX_CORNER);
  return tidy({ ...projection, corners });
}

export function withBlend(projection: Projection | undefined, edge: Edge, thousandths: number): Projection | undefined {
  return tidy({ ...projection, blend: { ...projection?.blend, [edge]: clamp(Math.round(thousandths), 0, MAX_BLEND) } });
}

export function withGamma(projection: Projection | undefined, hundredths: number): Projection | undefined {
  return tidy({ ...projection, blend: { ...projection?.blend, gamma: clamp(Math.round(hundredths), 100, 400) } });
}

export function withGrid(projection: Projection | undefined, grid: boolean): Projection | undefined {
  return tidy({ ...projection, grid });
}

/** Where a mesh control point rests, with nothing pushed: an even grid over the output. */
export function restOf(index: number): Point {
  return [Math.round(((index % MESH_SIZE) * 1000) / (MESH_SIZE - 1)), Math.round((Math.floor(index / MESH_SIZE) * 1000) / (MESH_SIZE - 1))];
}

export function meshOf(projection: Projection | undefined): Point[] {
  return projection?.mesh ?? Array.from({ length: MESH_SIZE * MESH_SIZE }, () => [0, 0] as Point);
}

/** The projection with one control point of the mesh pushed to `push`, kept in range. */
export function withPush(projection: Projection | undefined, index: number, push: Point): Projection | undefined {
  const mesh = meshOf(projection).map((point) => [...point] as Point);
  mesh[index] = [clamp(Math.round(push[0]), -MAX_PUSH, MAX_PUSH), clamp(Math.round(push[1]), -MAX_PUSH, MAX_PUSH)];
  return tidy({ ...projection, mesh });
}

export function withoutMesh(projection: Projection | undefined): Projection | undefined {
  return tidy({ ...projection, mesh: undefined });
}

const clampPoint = (point: Point): Point => [clamp(Math.round(point[0]), MIN_CORNER, MAX_CORNER), clamp(Math.round(point[1]), MIN_CORNER, MAX_CORNER)];

/** A new mask: a rectangle over the middle of the output, to be dragged where it belongs. */
export function withNewMask(projection: Projection | undefined): Projection | undefined {
  const masks = projection?.masks ?? [];
  if (masks.length >= MAX_MASKS) return projection;
  const shape: Point[] = [[350, 350], [650, 350], [650, 650], [350, 650]];
  return tidy({ ...projection, masks: [...masks, shape] });
}

export function withoutMask(projection: Projection | undefined, mask: number): Projection | undefined {
  return tidy({ ...projection, masks: (projection?.masks ?? []).filter((_, i) => i !== mask) });
}

/** One corner of one mask moved to `point`, kept in range. */
export function withMaskPoint(projection: Projection | undefined, mask: number, corner: number, point: Point): Projection | undefined {
  const masks = (projection?.masks ?? []).map((shape) => shape.map((p) => [...p] as Point));
  if (!masks[mask]?.[corner]) return projection;
  masks[mask][corner] = clampPoint(point);
  return tidy({ ...projection, masks });
}

/** A corner added to a mask half way along its last side. */
export function withMaskCorner(projection: Projection | undefined, mask: number): Projection | undefined {
  const masks = (projection?.masks ?? []).map((shape) => shape.map((p) => [...p] as Point));
  const shape = masks[mask];
  if (!shape || shape.length >= MAX_MASK_POINTS) return projection;
  const last = shape[shape.length - 1];
  const first = shape[0];
  shape.push(clampPoint([(last[0] + first[0]) / 2, (last[1] + first[1]) / 2]));
  return tidy({ ...projection, masks });
}

/** A corner taken off a mask, which keeps at least a triangle. */
export function withoutMaskCorner(projection: Projection | undefined, mask: number, corner: number): Projection | undefined {
  const masks = (projection?.masks ?? []).map((shape) => shape.map((p) => [...p] as Point));
  const shape = masks[mask];
  if (!shape || shape.length <= MIN_MASK_POINTS) return projection;
  shape.splice(corner, 1);
  return tidy({ ...projection, masks });
}

/** Drops what is the default, so that a stage that is not projected specially carries nothing. */
export function tidy(projection: Projection): Projection | undefined {
  const out: Projection = {};
  if (projection.corners && projection.corners.some((point, i) => point[0] !== FILL[i][0] || point[1] !== FILL[i][1])) out.corners = projection.corners;
  if (projection.mesh && projection.mesh.length === MESH_SIZE * MESH_SIZE && projection.mesh.some((push) => push[0] !== 0 || push[1] !== 0)) out.mesh = projection.mesh;
  const masks = projection.masks?.filter((mask) => mask.length >= MIN_MASK_POINTS);
  if (masks && masks.length > 0) out.masks = masks;
  const blend = projection.blend;
  if (blend && ((blend.left ?? 0) || (blend.right ?? 0) || (blend.top ?? 0) || (blend.bottom ?? 0))) {
    out.blend = {};
    for (const edge of EDGES) if (blend[edge]) out.blend[edge] = blend[edge];
    if (blend.gamma !== undefined && blend.gamma !== DEFAULT_GAMMA) out.blend.gamma = blend.gamma;
  } else if (blend && blend.gamma !== undefined && blend.gamma !== DEFAULT_GAMMA) {
    // Remembered so that a gamma set before the blend is not lost.
    out.blend = { gamma: blend.gamma };
  }
  if (projection.grid) out.grid = true;
  return Object.keys(out).length > 0 ? out : undefined;
}

/** Thousandths as the percent the fields show, without float noise. */
export const percent = (thousandths: number) => Math.round(thousandths) / 10;
