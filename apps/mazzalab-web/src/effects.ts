import type { EffectType, EqBand, OutputEffect } from "./api/types";

export const EFFECT_TYPES: EffectType[] = ["eq", "compressor", "limiter", "delay"];

/** The most bands an EQ has. */
export const MAX_EQ_BANDS = 8;

/** A new effect with settings that do something sensible. */
export function newEffect(type: EffectType): OutputEffect {
  switch (type) {
    case "eq":
      return { type, bypass: false, bands: [{ shape: "peak", frequency: 1000, gain_db: 0, q: 1 }] };
    case "compressor":
      return { type, bypass: false, threshold_db: -18, ratio: 3, attack_ms: 10, release_ms: 120, makeup_db: 0 };
    case "limiter":
      return { type, bypass: false, ceiling_db: -1, release_ms: 80 };
    case "delay":
      return { type, bypass: false, time_ms: 250, feedback: 0.3, mix: 0.3 };
  }
}

/** A new EQ band, one octave above the last one. */
export function newBand(bands: readonly EqBand[]): EqBand {
  const last = bands[bands.length - 1]?.frequency ?? 500;
  return { shape: "peak", frequency: Math.min(16000, Math.round(last * 2)), gain_db: 0, q: 1 };
}

/** The list with the item at `index` moved by `by` places, as far as the ends allow. */
export function moved<T>(list: readonly T[], index: number, by: number): T[] {
  const to = Math.min(list.length - 1, Math.max(0, index + by));
  if (index < 0 || index >= list.length || to === index) return [...list];
  const next = [...list];
  const [item] = next.splice(index, 1);
  next.splice(to, 0, item);
  return next;
}

/** The list without the item at `index`. */
export function without<T>(list: readonly T[], index: number): T[] {
  return list.filter((_, at) => at !== index);
}

/** The list with `patch` applied to the item at `index`. */
export function patched<T extends object>(list: readonly T[], index: number, patch: Partial<T>): T[] {
  return list.map((item, at) => (at === index ? { ...item, ...patch } : item));
}
