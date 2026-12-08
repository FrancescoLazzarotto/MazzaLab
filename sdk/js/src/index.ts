/**
 * A small client for the MazzaLab show server: the HTTP API and the live
 * WebSocket. No runtime dependencies; it uses the `fetch` and `WebSocket` of
 * the browser, Node 22+ or Deno, or the ones you hand it.
 */

export type Id = string;

/** What a passcode grants, and whether the show has passcodes at all. */
export interface Access {
  required: boolean;
  /** This server is a hot backup following another: everyone only watches. */
  following: boolean;
  /** The name of whoever locked the show against changes (nobody can edit while it is locked), or null. */
  locked: string | null;
  /** This client could edit were the show not locked, so it may lock and unlock it. */
  can_lock: boolean;
  view: boolean;
  control: boolean;
  edit: boolean;
}

/** The show as `GET /api/snapshot` describes it; the cues and settings are plain JSON (see the API description). */
export interface Snapshot {
  revision: number;
  dirty: boolean;
  recovered?: boolean;
  can_undo: boolean;
  can_redo: boolean;
  current_list: Id;
  selection?: Id | null;
  workspace: { id: Id; name: string; settings: Record<string, unknown>; cue_lists: { id: Id; name: string; cart?: boolean; cues: Record<string, unknown>[] }[] };
}

export interface RunningCue {
  cue: Id;
  phase: "pre_wait" | "action";
  elapsed: number;
  length?: number | null;
  paused?: boolean;
}

/** Live playback state. */
export interface Status {
  now: number;
  panicking: boolean;
  playheads: { list: Id; cue: Id | null }[];
  running: RunningCue[];
  loaded?: { cue: Id; time: number }[];
}

export interface PreflightIssue {
  severity: "error" | "warning" | "info";
  cue?: Id;
  key: string;
  detail: string;
}

/** Something a client asks the show to do. Running the show needs `control`, changing it `edit`. */
export type Command =
  | { command: "go"; list?: Id }
  | { command: "start" | "stop" | "pause" | "resume"; cue: Id }
  | { command: "fade_out"; cue: Id; duration?: number }
  | { command: "load"; cue: Id; time?: number }
  | { command: "stop_all" | "pause_all" | "resume_all" | "panic" | "reset" | "undo" | "redo" }
  | { command: "set_playhead"; list?: Id; cue: Id | null }
  | { command: "playhead_next" | "playhead_previous"; list?: Id }
  | { command: "select"; cue: Id | null }
  | { command: "set_current_list"; list: Id }
  | { command: "update_cue"; cue: Record<string, unknown> }
  | { command: "insert_cue"; container: { kind: "list" | "group"; id: Id }; index?: number; cue: Record<string, unknown> }
  | { command: "move_cue"; cue: Id; container: { kind: "list" | "group"; id: Id }; index?: number }
  | { command: "delete_cue"; cue: Id }
  | { command: "add_cue_list"; name: string; cart?: boolean }
  | { command: "rename_cue_list"; list: Id; name: string }
  | { command: "delete_cue_list"; list: Id }
  | { command: "rename_workspace"; name: string }
  | { command: "update_settings"; settings: Record<string, unknown> }
  | { command: "set_numbers"; numbers: [Id, string | null][] }
  | { command: "batch"; commands: Command[] };

/** An engine event; `at` is in seconds on the server's clock. */
export interface EngineEvent {
  at: number;
  kind: string;
  cue?: Id;
  list?: Id;
  [key: string]: unknown;
}

/** What the server sends over the WebSocket. */
export type ServerMessage =
  | { type: "snapshot"; snapshot: Snapshot }
  | { type: "status"; status: Status }
  | { type: "events"; events: EngineEvent[] }
  | { type: "meters"; peaks: number[] }
  | { type: "audio"; audio: Record<string, unknown> }
  | { type: "notice"; notice: { level: "info" | "warning" | "error"; message: string } }
  | { type: "dmx"; levels: [number, number, number][] }
  | { type: "midi_in"; event: { kind: string; channel: number; number: number; value?: number } }
  | { type: "stage"; now: number; stages: unknown[]; items: unknown[] }
  | { type: "timecode"; timecode: string; format: string }
  | { type: "result"; id: number; error?: string };

/** A request the server refused or could not carry out. */
export class ApiError extends Error {
  constructor(
    message: string,
    /** The HTTP status. */
    readonly status: number,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

export interface ConnectOptions {
  /** A passcode, when the show has them. */
  passcode?: string;
  /** Another `fetch`, for tests or older runtimes. */
  fetch?: typeof fetch;
  /** Another `WebSocket` class. */
  WebSocket?: typeof WebSocket;
  /** The pause before the first reconnection and the longest one, in ms; each failure doubles it. */
  reconnect?: { minMs?: number; maxMs?: number } | false;
}

type Handler = (message: ServerMessage) => void;

const HTTP_URL = /^https?:\/\//;

/** A connection to one server. Make it with {@link connect}. */
export class MazzaLab {
  readonly baseUrl: string;
  private readonly fetcher: typeof fetch;
  private readonly socketClass: typeof WebSocket | undefined;
  private readonly passcode: string | undefined;
  private readonly reconnect: { minMs: number; maxMs: number } | false;
  private readonly handlers = new Set<Handler>();
  private socket: WebSocket | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private failures = 0;
  private closed = false;

  constructor(url: string, options: ConnectOptions = {}) {
    if (!HTTP_URL.test(url)) throw new TypeError(`expected an http:// or https:// address, got ${url}`);
    this.baseUrl = url.replace(/\/+$/, "");
    this.passcode = options.passcode;
    this.fetcher = options.fetch ?? ((...args) => fetch(...args));
    this.socketClass = options.WebSocket ?? (typeof WebSocket === "undefined" ? undefined : WebSocket);
    this.reconnect = options.reconnect === false ? false : { minMs: options.reconnect?.minMs ?? 250, maxMs: options.reconnect?.maxMs ?? 5000 };
  }

  private async request<T>(path: string, init: RequestInit = {}): Promise<T> {
    const headers: Record<string, string> = { ...(init.headers as Record<string, string> | undefined) };
    if (this.passcode) headers.authorization = `Bearer ${this.passcode}`;
    if (init.body !== undefined && !headers["content-type"]) headers["content-type"] = "application/json";
    const response = await this.fetcher(`${this.baseUrl}${path}`, { ...init, headers });
    const text = await response.text();
    let body: unknown = null;
    try {
      body = text ? JSON.parse(text) : null;
    } catch {
      // Not JSON: left as null.
    }
    if (!response.ok) {
      const message = (body as { error?: string } | null)?.error ?? response.statusText ?? `HTTP ${response.status}`;
      throw new ApiError(message, response.status);
    }
    return body as T;
  }

  /** What this client's passcode grants. Never needs one. */
  access(): Promise<Access> {
    return this.request("/api/access");
  }

  snapshot(): Promise<Snapshot> {
    return this.request("/api/snapshot");
  }

  status(): Promise<Status> {
    return this.request("/api/status");
  }

  /** What would not work if GO were pressed now. */
  async preflight(): Promise<PreflightIssue[]> {
    return (await this.request<{ issues: PreflightIssue[] }>("/api/preflight")).issues;
  }

  /** Runs a command; rejects with an {@link ApiError} when it is refused. */
  async command(command: Command): Promise<void> {
    await this.request("/api/command", { method: "POST", body: JSON.stringify(command) });
  }

  /** GO on a cue list (the current one by default). */
  go(list?: Id): Promise<void> {
    return this.command(list === undefined ? { command: "go" } : { command: "go", list });
  }

  start(cue: Id): Promise<void> {
    return this.command({ command: "start", cue });
  }

  stop(cue: Id): Promise<void> {
    return this.command({ command: "stop", cue });
  }

  pause(cue: Id): Promise<void> {
    return this.command({ command: "pause", cue });
  }

  /** Fades a running sound or video out over `duration` seconds (the show's panic fade by default) and stops it. */
  fadeOut(cue: Id, duration?: number): Promise<void> {
    return this.command({ command: "fade_out", cue, duration });
  }

  resume(cue: Id): Promise<void> {
    return this.command({ command: "resume", cue });
  }

  stopAll(): Promise<void> {
    return this.command({ command: "stop_all" });
  }

  pauseAll(): Promise<void> {
    return this.command({ command: "pause_all" });
  }

  resumeAll(): Promise<void> {
    return this.command({ command: "resume_all" });
  }

  /** Fades everything out and stops it. */
  panic(): Promise<void> {
    return this.command({ command: "panic" });
  }

  /** Stops everything and returns to the top of the list. */
  reset(): Promise<void> {
    return this.command({ command: "reset" });
  }

  setPlayhead(cue: Id | null, list?: Id): Promise<void> {
    return this.command(list === undefined ? { command: "set_playhead", cue } : { command: "set_playhead", cue, list });
  }

  playheadNext(list?: Id): Promise<void> {
    return this.command(list === undefined ? { command: "playhead_next" } : { command: "playhead_next", list });
  }

  playheadPrevious(list?: Id): Promise<void> {
    return this.command(list === undefined ? { command: "playhead_previous" } : { command: "playhead_previous", list });
  }

  /** Saves the show to its file. */
  async save(): Promise<void> {
    await this.request("/api/save", { method: "POST" });
  }

  /**
   * Calls `handler` with every message the server sends over the WebSocket,
   * opening it if it is not open. Returns a function that stops listening;
   * when the last listener is gone the socket closes. The connection is
   * reopened, with growing pauses, when it drops.
   */
  subscribe(handler: Handler): () => void {
    this.handlers.add(handler);
    this.closed = false;
    if (!this.socket && this.timer === undefined) this.open();
    return () => {
      this.handlers.delete(handler);
      if (this.handlers.size === 0) this.shutdown();
    };
  }

  /** Listens to one kind of message. */
  on<T extends ServerMessage["type"]>(type: T, handler: (message: Extract<ServerMessage, { type: T }>) => void): () => void {
    return this.subscribe((message) => {
      if (message.type === type) handler(message as Extract<ServerMessage, { type: T }>);
    });
  }

  /** Closes the WebSocket and stops reconnecting. */
  close(): void {
    this.handlers.clear();
    this.shutdown();
  }

  private socketUrl(): string {
    const url = `${this.baseUrl.replace(/^http/, "ws")}/ws`;
    return this.passcode ? `${url}?passcode=${encodeURIComponent(this.passcode)}` : url;
  }

  private open(): void {
    if (!this.socketClass) throw new Error("no WebSocket here: pass one in the options");
    this.timer = undefined;
    const socket = new this.socketClass(this.socketUrl());
    this.socket = socket;
    socket.onopen = () => {
      this.failures = 0;
    };
    socket.onmessage = (event) => {
      let message: ServerMessage;
      try {
        message = JSON.parse(String(event.data)) as ServerMessage;
      } catch {
        return;
      }
      for (const handler of [...this.handlers]) handler(message);
    };
    socket.onclose = () => {
      if (this.socket !== socket) return;
      this.socket = null;
      if (this.closed || this.reconnect === false || this.handlers.size === 0) return;
      const wait = Math.min(this.reconnect.maxMs, this.reconnect.minMs * 2 ** this.failures++);
      this.timer = setTimeout(() => this.open(), wait);
    };
  }

  private shutdown(): void {
    this.closed = true;
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.timer = undefined;
    const socket = this.socket;
    this.socket = null;
    socket?.close();
  }
}

/** Connects to a server: `connect("http://show-machine:53080", { passcode: "1234" })`. Nothing is sent until a call is made or a listener added. */
export function connect(url: string, options: ConnectOptions = {}): MazzaLab {
  return new MazzaLab(url, options);
}
