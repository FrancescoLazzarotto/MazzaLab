import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, connect, type ServerMessage } from "./index";

interface Call {
  url: string;
  init: RequestInit;
}

/** A `fetch` that records its calls and answers from a table of path to [status, body]. */
function mockFetch(answers: Record<string, [number, unknown]> = {}) {
  const calls: Call[] = [];
  const fetcher = (async (url: string, init: RequestInit = {}) => {
    calls.push({ url, init });
    const path = new URL(url).pathname;
    const [status, body] = answers[path] ?? [200, { ok: true }];
    return new Response(JSON.stringify(body), { status, statusText: status === 200 ? "OK" : "Failed", headers: { "content-type": "application/json" } });
  }) as unknown as typeof fetch;
  return { calls, fetcher };
}

class MockSocket {
  static all: MockSocket[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  closed = false;
  constructor(readonly url: string) {
    MockSocket.all.push(this);
  }
  close() {
    this.closed = true;
  }
  receive(message: ServerMessage) {
    this.onmessage?.({ data: JSON.stringify(message) });
  }
  drop() {
    this.onclose?.();
  }
}

const sockets = () => MockSocket.all;
const WS = MockSocket as unknown as typeof WebSocket;

beforeEach(() => {
  MockSocket.all = [];
  vi.useFakeTimers();
});
afterEach(() => vi.useRealTimers());

describe("HTTP calls", () => {
  it("sends the passcode as a bearer token and reads the answer", async () => {
    const { calls, fetcher } = mockFetch({ "/api/access": [200, { required: true, following: false, locked: null, can_lock: false, view: true, control: true, edit: false }] });
    const show = connect("http://host:53080/", { passcode: "1234", fetch: fetcher });
    expect(await show.access()).toMatchObject({ control: true, edit: false });
    expect(calls[0].url).toBe("http://host:53080/api/access");
    expect((calls[0].init.headers as Record<string, string>).authorization).toBe("Bearer 1234");
  });

  it("sends no authorization without a passcode", async () => {
    const { calls, fetcher } = mockFetch();
    await connect("http://host:53080", { fetch: fetcher }).status();
    expect((calls[0].init.headers as Record<string, string>).authorization).toBeUndefined();
  });

  it("posts commands as JSON", async () => {
    const { calls, fetcher } = mockFetch();
    const show = connect("http://host:53080", { fetch: fetcher });
    await show.go();
    await show.go("list-1");
    await show.start("a");
    await show.stopAll();
    await show.panic();
    await show.setPlayhead("b");
    const bodies = calls.map((call) => JSON.parse(String(call.init.body)));
    expect(bodies).toEqual([
      { command: "go" },
      { command: "go", list: "list-1" },
      { command: "start", cue: "a" },
      { command: "stop_all" },
      { command: "panic" },
      { command: "set_playhead", cue: "b" },
    ]);
    expect(calls.every((call) => call.url.endsWith("/api/command") && call.init.method === "POST")).toBe(true);
    expect((calls[0].init.headers as Record<string, string>)["content-type"]).toBe("application/json");
  });

  it("saves, and reads the pre-show check", async () => {
    const { calls, fetcher } = mockFetch({ "/api/preflight": [200, { issues: [{ severity: "error", key: "no_file", detail: "" }] }] });
    const show = connect("http://host:53080", { fetch: fetcher });
    expect(await show.preflight()).toHaveLength(1);
    await show.save();
    expect(calls[1].url).toBe("http://host:53080/api/save");
  });

  it("turns a refusal into an ApiError with the server's words", async () => {
    const { fetcher } = mockFetch({ "/api/command": [403, { error: "not allowed with this passcode" }] });
    const show = connect("http://host:53080", { fetch: fetcher });
    const failure = await show.go().catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(ApiError);
    expect(failure).toMatchObject({ status: 403, message: "not allowed with this passcode" });
  });

  it("wants an http address", () => {
    expect(() => connect("host:53080")).toThrow(TypeError);
  });
});

describe("live messages", () => {
  it("opens the WebSocket with the passcode, and hands messages to listeners", () => {
    const show = connect("http://host:53080", { passcode: "a b", WebSocket: WS });
    const seen: string[] = [];
    show.subscribe((message) => seen.push(message.type));
    const only: number[] = [];
    show.on("meters", (message) => only.push(message.peaks.length));
    expect(sockets()).toHaveLength(1);
    expect(sockets()[0].url).toBe("ws://host:53080/ws?passcode=a%20b");
    sockets()[0].receive({ type: "meters", peaks: [-20, -18] });
    sockets()[0].receive({ type: "notice", notice: { level: "info", message: "hi" } });
    expect(seen).toEqual(["meters", "notice"]);
    expect(only).toEqual([2]);
  });

  it("uses wss for https and ignores what it cannot read", () => {
    const show = connect("https://host", { WebSocket: WS });
    const seen: unknown[] = [];
    show.subscribe((message) => seen.push(message));
    expect(sockets()[0].url).toBe("wss://host/ws");
    sockets()[0].onmessage?.({ data: "not json" });
    expect(seen).toEqual([]);
  });

  it("reconnects with growing pauses after a drop, and starts over once connected", () => {
    const show = connect("http://host:53080", { WebSocket: WS, reconnect: { minMs: 100, maxMs: 400 } });
    show.subscribe(() => {});
    sockets()[0].drop();
    expect(sockets()).toHaveLength(1);
    vi.advanceTimersByTime(99);
    expect(sockets()).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(sockets()).toHaveLength(2);
    sockets()[1].drop();
    vi.advanceTimersByTime(199);
    expect(sockets()).toHaveLength(2);
    vi.advanceTimersByTime(1);
    expect(sockets()).toHaveLength(3);
    // Connected again: the pause is the shortest once more.
    sockets()[2].onopen?.();
    sockets()[2].drop();
    vi.advanceTimersByTime(100);
    expect(sockets()).toHaveLength(4);
    // Never longer than the longest.
    for (let n = 0; n < 5; n++) {
      sockets().at(-1)?.drop();
      vi.advanceTimersByTime(400);
    }
    expect(sockets().length).toBeGreaterThan(8);
  });

  it("closes the socket when the last listener leaves, and does not reconnect", () => {
    const show = connect("http://host:53080", { WebSocket: WS });
    const stop = show.subscribe(() => {});
    const other = show.subscribe(() => {});
    stop();
    expect(sockets()[0].closed).toBe(false);
    other();
    expect(sockets()[0].closed).toBe(true);
    vi.advanceTimersByTime(60_000);
    expect(sockets()).toHaveLength(1);
  });

  it("can be told not to reconnect, and close() stops everything", () => {
    const quiet = connect("http://host:53080", { WebSocket: WS, reconnect: false });
    quiet.subscribe(() => {});
    sockets()[0].drop();
    vi.advanceTimersByTime(60_000);
    expect(sockets()).toHaveLength(1);

    const show = connect("http://host:53080", { WebSocket: WS });
    show.subscribe(() => {});
    show.close();
    expect(sockets()[1].closed).toBe(true);
    vi.advanceTimersByTime(60_000);
    expect(sockets()).toHaveLength(2);
  });
});
