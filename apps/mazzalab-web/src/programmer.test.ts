import { describe, expect, it } from "vitest";
import { recordLines } from "./programmer";

describe("recording the programmer into a cue", () => {
  it("adds the lines after the cue's own", () => {
    expect(recordLines(["1 @ full"], ["front @ 50", "back @ 20"])).toEqual(["1 @ full", "front @ 50", "back @ 20"]);
    expect(recordLines([], ["front @ 50"])).toEqual(["front @ 50"]);
  });

  it("does not write a line twice in a row, and drops blank ones", () => {
    expect(recordLines(["front @ 50"], ["front @ 50", "  ", "back @ 20", "back @ 20"])).toEqual(["front @ 50", "back @ 20"]);
    expect(recordLines(["a @ 1"], [])).toEqual(["a @ 1"]);
  });
});
