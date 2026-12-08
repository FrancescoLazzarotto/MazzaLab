/** How a stage is put on a projector: a corner pin, edge fades, a grid. All in thousandths. */
export type Corners = [number, number][];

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

/** Drops what is the default, so that a stage that is not projected specially carries nothing. */
export function tidy(projection: Projection): Projection | undefined {
  const out: Projection = {};
  if (projection.corners && projection.corners.some((point, i) => point[0] !== FILL[i][0] || point[1] !== FILL[i][1])) out.corners = projection.corners;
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
