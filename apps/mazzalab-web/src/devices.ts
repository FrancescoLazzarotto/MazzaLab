import type { DeviceCommand, DeviceDescription, NetworkPatch } from "./api/types";
import { usesUrl } from "./networkPatch";

/** The message of a command with each `{placeholder}` filled by the parameter's default, `{{` and `}}` being braces. */
export function renderCommand(command: DeviceCommand): string {
  const defaults = new Map((command.parameters ?? []).map((parameter) => [parameter.name, String(parameter.default)]));
  // `{{` and `}}` are braces of the message itself.
  return command.message.replace(/\{\{|\}\}|\{([^{}]*)\}/g, (found, name?: string) => (name === undefined ? found[0] : (defaults.get(name) ?? found)));
}

/** A patch for a device: its protocol and port, and a place for the address to be typed. */
export function patchFor(device: DeviceDescription, taken: string[]): NetworkPatch {
  let name = device.name;
  for (let n = 2; taken.includes(name); n++) name = `${device.name} ${n}`;
  return {
    name,
    host: usesUrl(device.protocol) ? "http://192.168.1.20" : "192.168.1.20",
    port: device.port ?? 53000,
    protocol: device.protocol,
    device: device.id,
  };
}

/** A message with a line added under the ones there already. */
export function appendLine(message: string, line: string): string {
  return message.trim() === "" ? line : `${message.replace(/\n+$/, "")}\n${line}`;
}
