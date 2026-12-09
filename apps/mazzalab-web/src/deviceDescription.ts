import type { DeviceCommand, DeviceDescription, DeviceParameter, NetworkProtocol } from "./api/types";

/** The protocols a description can name, in the order a person looks for them. */
export const DEVICE_PROTOCOLS: NetworkProtocol[] = ["osc_udp", "osc_tcp", "http_get", "http_post", "plain_udp", "plain_tcp", "websocket"];

export const DEFAULT_PORTS: Partial<Record<NetworkProtocol, number>> = { osc_udp: 8000, osc_tcp: 8000, plain_udp: 7000, plain_tcp: 7000 };

/** A description to start from: one command, nothing filled in. */
export function blankDescription(): DeviceDescription {
  return { schema: 1, id: "", name: "", protocol: "osc_udp", commands: [{ name: "", message: "" }] };
}

/** The names between braces in a message; `{{` and `}}` are the braces themselves. */
export function placeholdersOf(message: string): string[] {
  const names: string[] = [];
  let i = 0;
  while (i < message.length) {
    if (message.startsWith("{{", i)) {
      i += 2;
    } else if (message[i] === "{") {
      const end = message.indexOf("}", i);
      if (end < 0) break;
      const name = message.slice(i + 1, end);
      if (name && !names.includes(name)) names.push(name);
      i = end + 1;
    } else {
      i++;
    }
  }
  return names;
}

/** An id made from a name: lowercase letters, digits and hyphens. */
export function idFrom(name: string): string {
  return name
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

/** A command with its message changed, and a parameter added for each placeholder that has none. */
export function withMessage(command: DeviceCommand, message: string): DeviceCommand {
  const known = command.parameters ?? [];
  const added: DeviceParameter[] = placeholdersOf(message)
    .filter((name) => /^[A-Za-z0-9_]+$/.test(name) && !known.some((parameter) => parameter.name === name))
    .map((name) => ({ name, type: "string", default: "" }));
  const parameters = [...known, ...added];
  return { ...command, message, ...(parameters.length > 0 ? { parameters } : {}) };
}

export type Problem =
  | { code: "id" }
  | { code: "name" }
  | { code: "noCommands" }
  | { code: "commandIncomplete"; command: number }
  | { code: "undeclared"; command: number; name: string }
  | { code: "badParameterName"; command: number; name: string }
  | { code: "badDefault"; command: number; name: string };

/** What is wrong with a description, as the server will see it; empty when it is sound. */
export function problemsOf(description: DeviceDescription): Problem[] {
  const out: Problem[] = [];
  if (!/^[a-z0-9-]+$/.test(description.id)) out.push({ code: "id" });
  if (!description.name.trim()) out.push({ code: "name" });
  if (description.commands.length === 0) out.push({ code: "noCommands" });
  description.commands.forEach((command, index) => {
    if (!command.name.trim() || !command.message) out.push({ code: "commandIncomplete", command: index });
    const parameters = command.parameters ?? [];
    for (const name of placeholdersOf(command.message)) {
      if (!parameters.some((parameter) => parameter.name === name)) out.push({ code: "undeclared", command: index, name });
    }
    for (const parameter of parameters) {
      if (!/^[A-Za-z0-9_]+$/.test(parameter.name)) out.push({ code: "badParameterName", command: index, name: parameter.name });
      if (!defaultFits(parameter)) out.push({ code: "badDefault", command: index, name: parameter.name });
    }
  });
  return out;
}

/** Whether a parameter's default is of its type and within its range. */
export function defaultFits(parameter: DeviceParameter): boolean {
  const type = parameter.type ?? "string";
  if (type === "string") return true;
  const number = typeof parameter.default === "number" ? parameter.default : Number(String(parameter.default).trim());
  if (String(parameter.default).trim() === "" || !Number.isFinite(number)) return false;
  if (type === "integer" && !Number.isInteger(number)) return false;
  if (parameter.min !== undefined && number < parameter.min) return false;
  if (parameter.max !== undefined && number > parameter.max) return false;
  return true;
}

/** The file's text: what is empty is left out, and the port only where the protocol has one. */
export function descriptionJson(description: DeviceDescription): string {
  const clean = (text: string | undefined) => text?.trim() || undefined;
  const hasPort = description.protocol !== "http_get" && description.protocol !== "http_post" && description.protocol !== "websocket";
  const out: DeviceDescription = {
    schema: 1,
    id: description.id,
    name: description.name.trim(),
    manufacturer: clean(description.manufacturer),
    category: clean(description.category),
    description: clean(description.description),
    protocol: description.protocol,
    port: hasPort ? description.port : undefined,
    commands: description.commands.map((command) => ({
      name: command.name.trim(),
      description: clean(command.description),
      message: command.message,
      parameters: command.parameters && command.parameters.length > 0 ? command.parameters : undefined,
    })),
  };
  return JSON.stringify(out, null, 2);
}
