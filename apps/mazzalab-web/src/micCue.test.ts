import { describe, expect, it } from "vitest";
import type { Cue, InputDevice } from "./api/types";
import { startingMicMatrix, asAudioCue, formatChannels, micSummary, missingChannels, parseChannels, takenChannels } from "./micCue";

type Mic = Extract<Cue, { type: "mic" }>;
const mic = (extra: Partial<Mic> = {}): Mic => ({ id: "m", type: "mic", ...extra }) as Mic;
const device: InputDevice = { id: "usb-1", name: "Desk interface", host: "WASAPI", is_default: false, max_channels: 4 };

describe("mic cue", () => {
  it("reads channels typed with commas and ranges", () => {
    expect(parseChannels("1, 2")).toEqual([1, 2]);
    expect(parseChannels("3-5;1")).toEqual([1, 3, 4, 5]);
    expect(parseChannels("2 2 2")).toEqual([2]);
    expect(parseChannels("x, 0, -3, 4")).toEqual([4]);
    expect(parseChannels("")).toEqual([]);
  });

  it("writes runs of channels short", () => {
    expect(formatChannels([1, 2])).toBe("1, 2");
    expect(formatChannels([1, 2, 3, 4])).toBe("1-4");
    expect(formatChannels([5, 1, 2, 3, 7])).toBe("1-3, 5, 7");
    expect(formatChannels([])).toBe("");
  });

  it("takes the first channel when none is listed", () => {
    expect(takenChannels(mic())).toEqual([1]);
    expect(takenChannels(mic({ channels: [] }))).toEqual([1]);
    expect(takenChannels(mic({ channels: [3, 4] }))).toEqual([3, 4]);
  });

  it("finds channels the device does not have", () => {
    expect(missingChannels([1, 2, 5], device)).toEqual([5]);
    expect(missingChannels([9], undefined)).toEqual([]);
  });

  it("dresses the cue as an audio cue with a row per channel taken", () => {
    const dressed = asAudioCue(mic({ channels: [1, 2, 3], matrix: [[0, null]] }));
    expect(dressed.media_channels).toBe(3);
    expect(dressed.matrix).toEqual([[0, null]]);
    expect(asAudioCue(mic()).media_channels).toBe(1);
  });

  it("starts custom routing from the default one", () => {
    expect(startingMicMatrix(1, 2)).toEqual([[0, 0]]);
    expect(startingMicMatrix(2, 2)).toEqual([[0, null], [null, 0]]);
  });

  it("sums the cue up for the list", () => {
    expect(micSummary(mic())).toBe("ch 1");
    expect(micSummary(mic({ channels: [1, 2], device: "usb-1" }), [device])).toBe("ch 1, 2 · Desk interface");
    expect(micSummary(mic({ device: "gone" }), [device])).toBe("ch 1 · gone");
  });
});
