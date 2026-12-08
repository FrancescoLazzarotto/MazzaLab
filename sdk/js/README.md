# MazzaLab client for JavaScript and TypeScript

A small client for the MazzaLab show server: the HTTP API and the live
WebSocket, with no runtime dependencies. It uses the `fetch` and `WebSocket`
of the browser, Node 22 and later, or Deno, or the ones you pass in. It is not
published anywhere; copy `src/index.ts` into a project, or depend on this
folder.

```ts
import { connect } from "./src/index";

const show = connect("http://show-machine:53080", { passcode: "1234" });

const access = await show.access(); // { required, following, locked, can_lock, view, control, edit }
const snapshot = await show.snapshot(); // the cue lists, cues and settings
const status = await show.status(); // what is running, the playheads

await show.go(); // GO on the current cue list
await show.start("5b2c…"); // start a cue by id
await show.panic();

// Live messages: status, events, notices, meters, snapshots...
const stop = show.on("status", ({ status }) => console.log(status.running.length, "running"));
show.on("notice", ({ notice }) => console.log(notice.level, notice.message));
// ...or everything:
show.subscribe((message) => console.log(message.type));

stop(); // this listener
show.close(); // the socket, for good
```

## What it does

- `access()`, `snapshot()`, `status()`, `preflight()`, `save()`.
- `command(cmd)` for any command (see `Command`), and shortcuts: `go`, `start`,
  `stop`, `pause`, `resume`, `stopAll`, `pauseAll`, `resumeAll`, `panic`, `reset`,
  `setPlayhead`, `playheadNext`, `playheadPrevious`.
- A refused or failed request rejects with an `ApiError` that has the server's
  message and the HTTP `status` (401: a passcode is needed; 403: the passcode does
  not allow it).
- `subscribe(handler)` and `on(type, handler)` open the WebSocket when the first
  listener arrives and close it when the last one leaves. If it drops, it opens
  again after 250 ms, then 500, 1000... up to 5 s (`reconnect: { minMs, maxMs }`
  to change, `reconnect: false` for never). Read the snapshot again after a
  reconnection: the server sends a fresh one as the first message.
- The passcode goes as `Authorization: Bearer` on requests and as `?passcode=` on
  the WebSocket address.

The full list of endpoints and messages is in `docs/protocols/openapi.yaml` and
`docs/protocols/websocket.schema.json`; what the commands do is in
`docs/protocols/client-api.md`.

## Tests

```
npm install
npm test
```

The tests use a mocked `fetch` and `WebSocket`; no server is needed.
