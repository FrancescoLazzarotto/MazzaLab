import { describe, expect, it } from "vitest";
import { addEffect, changeEffect, clampAmount, cssFilter } from "./pictureEffects";

describe("the CSS filter of the effects", () => {
  it("lists them in order with their units", () => {
    expect(cssFilter([{ kind: "saturation", amount: 150 }, { kind: "hue", amount: 90 }, { kind: "blur", amount: 4 }])).toBe("saturate(150%) hue-rotate(90deg) blur(4px)");
    expect(cssFilter([{ kind: "invert", amount: 100 }, { kind: "brightness", amount: 50 }])).toBe("invert(100%) brightness(50%)");
  });

  it("leaves out what does nothing, and is empty when nothing is left", () => {
    expect(cssFilter(undefined)).toBeUndefined();
    expect(cssFilter([])).toBeUndefined();
    expect(cssFilter([{ kind: "brightness", amount: 100 }, { kind: "hue", amount: 360 }, { kind: "blur", amount: 0 }])).toBeUndefined();
  });

  it("keeps amounts within what they mean", () => {
    expect(clampAmount("brightness", 9000)).toBe(400);
    expect(clampAmount("grayscale", -4)).toBe(0);
    expect(clampAmount("hue", Number.NaN)).toBe(0);
    expect(cssFilter([{ kind: "sepia", amount: 900 }])).toBe("sepia(100%)");
  });
});

describe("editing the list", () => {
  it("adds an effect at a setting that shows", () => {
    expect(addEffect(undefined, "blur")).toEqual([{ kind: "blur", amount: 8 }]);
    expect(addEffect([{ kind: "sepia", amount: 100 }], "hue")).toHaveLength(2);
  });

  it("changes or takes out one, and has nothing when none are left", () => {
    const effects = addEffect(addEffect(undefined, "blur"), "sepia");
    expect(changeEffect(effects, 0, { amount: 3 })?.[0]).toEqual({ kind: "blur", amount: 3 });
    expect(changeEffect(effects, 1, { kind: "invert" })?.[1].kind).toBe("invert");
    expect(changeEffect(effects, 0, undefined)).toEqual([{ kind: "sepia", amount: 100 }]);
    expect(changeEffect([{ kind: "blur", amount: 1 }], 0, undefined)).toBeUndefined();
  });
});
