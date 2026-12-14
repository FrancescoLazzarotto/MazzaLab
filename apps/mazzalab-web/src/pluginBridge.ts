/** What a plugin panel's page may ask the interface, and what it gets. */

export interface PluginPanel {
  id: string;
  title: string;
  url: string;
}

export type Trust = "unsigned" | "untrusted" | "trusted";

export interface PluginInfo {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  trust: Trust;
  /** It asks to control the show and is trusted: its panels may send commands. */
  control: boolean;
  wants_control: boolean;
  devices: number;
  panels: PluginPanel[];
}

export interface PluginList {
  api: number;
  plugins: PluginInfo[];
  problems: { folder: string; message: string }[];
}

/** Version 1 of the messages between a panel's page and the interface. */
export const BRIDGE = 1;

export type PanelRequest = { mazzalab: typeof BRIDGE; id: number; op: "snapshot" } | { mazzalab: typeof BRIDGE; id: number; op: "command"; command: unknown };

export function isPanelRequest(data: unknown): data is PanelRequest {
  if (typeof data !== "object" || data === null) return false;
  const request = data as Record<string, unknown>;
  if (request.mazzalab !== BRIDGE || typeof request.id !== "number") return false;
  if (request.op === "snapshot") return true;
  return request.op === "command" && typeof request.command === "object" && request.command !== null && typeof (request.command as { command?: unknown }).command === "string";
}

export type Answer = { mazzalab: typeof BRIDGE; id: number; ok: true; result?: unknown } | { mazzalab: typeof BRIDGE; id: number; ok: false; error: string };

/** What to do with a request: answer it now, send a command, or refuse. */
export type Decision = { kind: "snapshot" } | { kind: "command"; command: object } | { kind: "refuse"; error: string };

export function decide(request: PanelRequest, plugin: Pick<PluginInfo, "control">): Decision {
  if (request.op === "snapshot") return { kind: "snapshot" };
  if (!plugin.control) return { kind: "refuse", error: "this plugin may not control the show (it must ask for it and be signed with a trusted key)" };
  return { kind: "command", command: request.command as object };
}

export const answer = (id: number, result?: unknown): Answer => ({ mazzalab: BRIDGE, id, ok: true, result });
export const refusal = (id: number, error: string): Answer => ({ mazzalab: BRIDGE, id, ok: false, error });
