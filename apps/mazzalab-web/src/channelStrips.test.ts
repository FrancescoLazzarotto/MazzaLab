import { describe, expect, it } from "vitest";
import { tidy } from "./components/ChannelStrips";

describe("tidy", () => {
  it("drops neutral channels from the end and keeps the ones in between", () => {
    expect(tidy([{ name: "L" }, {}, { mute: true }, {}, { level_db: 0 }])).toEqual([{ name: "L" }, {}, { mute: true }]);
  });
  it("says nothing when no channel is set", () => {
    expect(tidy([{}, { delay_ms: 0 }])).toBeUndefined();
    expect(tidy([])).toBeUndefined();
  });
});
