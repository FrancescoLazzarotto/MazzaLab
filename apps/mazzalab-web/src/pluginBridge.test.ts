import { describe, expect, it } from "vitest";
import { decide, isPanelRequest } from "./pluginBridge";

describe("plugin bridge", () => {
  it("accepts only the requests of this version", () => {
    expect(isPanelRequest({ mazzalab: 1, id: 1, op: "snapshot" })).toBe(true);
    expect(isPanelRequest({ mazzalab: 1, id: 2, op: "command", command: { command: "go" } })).toBe(true);
    expect(isPanelRequest({ mazzalab: 2, id: 1, op: "snapshot" })).toBe(false);
    expect(isPanelRequest({ mazzalab: 1, op: "snapshot" })).toBe(false);
    expect(isPanelRequest({ mazzalab: 1, id: 1, op: "command", command: "go" })).toBe(false);
    expect(isPanelRequest({ mazzalab: 1, id: 1, op: "command", command: {} })).toBe(false);
    expect(isPanelRequest(null)).toBe(false);
    expect(isPanelRequest("go")).toBe(false);
  });

  it("lets any plugin look, and only a trusted one that asked send commands", () => {
    const request = { mazzalab: 1 as const, id: 3, op: "command" as const, command: { command: "go" } };
    expect(decide({ mazzalab: 1, id: 1, op: "snapshot" }, { control: false })).toEqual({ kind: "snapshot" });
    expect(decide(request, { control: false }).kind).toBe("refuse");
    expect(decide(request, { control: true })).toEqual({ kind: "command", command: { command: "go" } });
  });
});
