import { describe, expect, it } from "vitest";
import type { DeviceDescription } from "./api/types";
import { appendLine, patchFor, renderCommand } from "./devices";

const projector: DeviceDescription = {
  schema: 1,
  id: "pjlink-projector",
  name: "Projector",
  protocol: "plain_tcp",
  port: 4352,
  commands: [{ name: "Input", message: "%1INPT {input}\\r", parameters: [{ name: "input", type: "integer", default: 31 }] }],
};

describe("devices", () => {
  it("fills a command with its defaults", () => {
    expect(renderCommand(projector.commands[0])).toBe("%1INPT 31\\r");
    expect(renderCommand({ name: "x", message: "/go/{a}/{a}", parameters: [{ name: "a", default: "7" }] })).toBe("/go/7/7");
    expect(renderCommand({ name: "x", message: "{{\"v\":{a}}}", parameters: [{ name: "a", default: 1 }] })).toBe('{"v":1}');
  });

  it("makes a patch with the device's protocol and port, and a name that is free", () => {
    expect(patchFor(projector, [])).toMatchObject({ name: "Projector", port: 4352, protocol: "plain_tcp", device: "pjlink-projector" });
    expect(patchFor(projector, ["Projector", "Projector 2"]).name).toBe("Projector 3");
    const web: DeviceDescription = { ...projector, protocol: "http_get", port: undefined };
    expect(patchFor(web, []).host).toMatch(/^http:/);
  });

  it("adds a line under the ones there already", () => {
    expect(appendLine("", "/go")).toBe("/go");
    expect(appendLine("/stop\n", "/go")).toBe("/stop\n/go");
  });
});
