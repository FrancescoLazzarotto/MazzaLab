import { describe, expect, it } from "vitest";
import { OflError, parameterOf, parseOflFixture } from "./ofl";

const SPOT = JSON.stringify({
  name: "Moving Spot",
  availableChannels: {
    Dimmer: { capability: { type: "Intensity" } },
    Pan: { fineChannelAliases: ["Pan fine"], capability: { type: "Pan", angleStart: "0deg", angleEnd: "540deg" } },
    Tilt: { fineChannelAliases: ["Tilt fine", "Tilt ultra"], capability: { type: "Tilt" } },
    Red: { capability: { type: "ColorIntensity", color: "Red" } },
    "Warm White": { capability: { type: "ColorIntensity", color: "WarmWhite" } },
    Shutter: { capabilities: [{ type: "ShutterStrobe", shutterEffect: "Open" }, { type: "ShutterStrobe", shutterEffect: "Strobe" }] },
    "Color Wheel": { capabilities: [{ type: "NoFunction" }, { type: "WheelSlot" }, { type: "ColorPreset" }] },
    Macro: { capabilities: [{ type: "Effect" }, { type: "Speed" }] },
  },
  modes: [
    { name: "Short", channels: ["Dimmer", "Pan", "Tilt"] },
    { name: "Full", shortName: "16ch", channels: ["Dimmer", "Pan", "Pan fine", "Tilt", "Tilt fine", "Tilt ultra", null, "Red", "Warm White", "Shutter", "Color Wheel", "Macro", "Gobo"] },
  ],
});

describe("Open Fixture Library import", () => {
  it("gives each channel the name a Light cue uses", () => {
    const fixture = parseOflFixture(SPOT);
    expect(fixture.name).toBe("Moving Spot");
    expect(fixture.modes.map((mode) => mode.name)).toEqual(["Short", "Full"]);
    expect(fixture.modes[0].parameters).toEqual(["intensity", "pan", "tilt"]);
    expect(fixture.modes[1].parameters).toEqual([
      "intensity",
      "pan",
      "pan fine",
      "tilt",
      "tilt fine",
      "tilt ultra fine",
      "unused",
      "red",
      "warm white",
      "strobe",
      // Several things on one channel, and a channel nobody described, keep their own names.
      "color wheel",
      "macro",
      "gobo",
    ]);
  });

  it("names a channel after its one function, or after itself", () => {
    expect(parameterOf("Master", { capability: { type: "Intensity" } })).toBe("intensity");
    expect(parameterOf("Lamp", { capabilities: [{ type: "NoFunction" }, { type: "Intensity" }] })).toBe("intensity");
    expect(parameterOf("UV", { capability: { type: "ColorIntensity", color: "UV" } })).toBe("uv");
    expect(parameterOf("  Gobo Wheel ", { capability: { type: "WheelSlot" } })).toBe("gobo wheel");
    expect(parameterOf("Unknown", undefined)).toBe("unknown");
  });

  it("refuses what is not a fixture, and matrix fixtures", () => {
    for (const text of ["", "not json", "[]", "{}", JSON.stringify({ name: "x", modes: [] }), JSON.stringify({ name: "x", modes: [{ name: "a" }] })]) {
      expect(() => parseOflFixture(text), text).toThrow(OflError);
    }
    const matrix = JSON.stringify({ name: "Bar", modes: [{ name: "m", channels: ["Dimmer", { insert: "matrixChannels", repeatFor: "eachPixelXYZ", channelOrder: "perPixel", templateChannels: ["Red"] }] }] });
    expect(() => parseOflFixture(matrix)).toThrow(expect.objectContaining({ reason: "matrix" }));
  });
});
