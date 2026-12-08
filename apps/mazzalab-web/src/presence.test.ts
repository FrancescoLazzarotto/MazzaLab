import { describe, expect, it } from "vitest";
import type { Peer } from "./api/types";
import { cleanName, editorsByCue, initials, othersOf } from "./presence";

const peers: Peer[] = [
  { id: 1, name: "Anna Rossi", role: "edit", editing: "cue-a" },
  { id: 2, name: "Bruno", role: "edit", editing: "cue-a" },
  { id: 3, name: "Carla", role: "view" },
];

describe("presence", () => {
  it("leaves this client out of the others", () => {
    expect(othersOf(peers, 1).map((peer) => peer.id)).toEqual([2, 3]);
    expect(othersOf(peers, null)).toHaveLength(3);
  });

  it("says who else has each cue open", () => {
    expect(editorsByCue(peers, 1)).toEqual(new Map([["cue-a", ["Bruno"]]]));
    expect(editorsByCue(peers, 3).get("cue-a")).toEqual(["Anna Rossi", "Bruno"]);
  });

  it("makes initials", () => {
    expect(initials("Anna Rossi")).toBe("AR");
    expect(initials("bruno")).toBe("BR");
    expect(initials("  ")).toBe("?");
  });

  it("keeps a name short and plain", () => {
    expect(cleanName("  Anna  ")).toBe("Anna");
    expect(cleanName("x".repeat(60))).toHaveLength(32);
    expect(cleanName(5)).toBe("");
  });
});
