import type { PictureEffect, PictureEffectKind } from "./api/types";

/** The effects a picture can take, with what their amount is measured in and how far it goes. */
export const PICTURE_EFFECTS: { kind: PictureEffectKind; unit: "%" | "°" | "px"; neutral: number; min: number; max: number; step: number }[] = [
  { kind: "brightness", unit: "%", neutral: 100, min: 0, max: 400, step: 5 },
  { kind: "contrast", unit: "%", neutral: 100, min: 0, max: 400, step: 5 },
  { kind: "saturation", unit: "%", neutral: 100, min: 0, max: 400, step: 5 },
  { kind: "hue", unit: "°", neutral: 0, min: -360, max: 360, step: 5 },
  { kind: "grayscale", unit: "%", neutral: 0, min: 0, max: 100, step: 5 },
  { kind: "sepia", unit: "%", neutral: 0, min: 0, max: 100, step: 5 },
  { kind: "invert", unit: "%", neutral: 0, min: 0, max: 100, step: 5 },
  { kind: "blur", unit: "px", neutral: 0, min: 0, max: 100, step: 1 },
];

export function effectInfo(kind: PictureEffectKind) {
  return PICTURE_EFFECTS.find((info) => info.kind === kind) ?? PICTURE_EFFECTS[0];
}

/** An amount within what the effect means; the neutral one when it is not a number. */
export function clampAmount(kind: PictureEffectKind, amount: number): number {
  const info = effectInfo(kind);
  return Number.isFinite(amount) ? Math.min(info.max, Math.max(info.min, amount)) : info.neutral;
}

/** The effects as a CSS `filter`, which the browser's stage applies; empty when they do nothing. */
export function cssFilter(effects: PictureEffect[] | undefined): string | undefined {
  const parts = (effects ?? []).flatMap((effect) => {
    const amount = clampAmount(effect.kind, effect.amount);
    switch (effect.kind) {
      case "brightness":
        return amount === 100 ? [] : [`brightness(${amount}%)`];
      case "contrast":
        return amount === 100 ? [] : [`contrast(${amount}%)`];
      case "saturation":
        return amount === 100 ? [] : [`saturate(${amount}%)`];
      case "hue":
        return amount % 360 === 0 ? [] : [`hue-rotate(${amount}deg)`];
      case "grayscale":
        return amount === 0 ? [] : [`grayscale(${amount}%)`];
      case "sepia":
        return amount === 0 ? [] : [`sepia(${amount}%)`];
      case "invert":
        return amount === 0 ? [] : [`invert(${amount}%)`];
      case "blur":
        return amount === 0 ? [] : [`blur(${amount}px)`];
    }
  });
  return parts.length > 0 ? parts.join(" ") : undefined;
}

/** The list with one more effect, at a setting that shows what it does. */
export function addEffect(effects: PictureEffect[] | undefined, kind: PictureEffectKind): PictureEffect[] {
  const shown: Record<PictureEffectKind, number> = { brightness: 130, contrast: 130, saturation: 150, hue: 90, grayscale: 100, sepia: 100, invert: 100, blur: 8 };
  return [...(effects ?? []), { kind, amount: shown[kind] }];
}

/** The list with the effect at `index` changed (`undefined` takes it out); `undefined` when none are left, so that a cue without effects has none. */
export function changeEffect(effects: PictureEffect[], index: number, patch: Partial<PictureEffect> | undefined): PictureEffect[] | undefined {
  const next = effects.flatMap((effect, position) => (position !== index ? [effect] : patch === undefined ? [] : [{ ...effect, ...patch }]));
  return next.length > 0 ? next : undefined;
}
