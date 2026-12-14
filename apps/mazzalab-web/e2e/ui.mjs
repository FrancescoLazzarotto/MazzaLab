// End-to-end check of the web UI: a real server, the built UI and a real
// browser. Run `npm run build` first, then `npm run e2e`.
//
//   MAZZALAB_SERVER_BIN  the server binary   (default: ../../target/debug/mazzalab-server)
//   CHROME_PATH          a Chrome or Edge     (default: the usual places)
//
// What it does: opens the UI, adds a Script cue and a Light cue from the
// toolbox, edits them in the inspector the way an operator would, and reads
// the show back from the server to see that what was typed is what is kept.

import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../../..");
const windows = process.platform === "win32";
const serverBin = process.env.MAZZALAB_SERVER_BIN ?? join(root, "target/debug", windows ? "mazzalab-server.exe" : "mazzalab-server");
const chrome = [
  process.env.CHROME_PATH,
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
].find((path) => path && existsSync(path));
const uiDir = resolve(here, "../dist");
const port = Number(process.env.MAZZALAB_E2E_PORT ?? 53981);

function fail(message) {
  console.error(`e2e: ${message}`);
  process.exitCode = 1;
}

if (!existsSync(serverBin)) throw new Error(`no server at ${serverBin}: build it, or set MAZZALAB_SERVER_BIN`);
if (!existsSync(join(uiDir, "index.html"))) throw new Error("the UI is not built: run `npm run build`");
if (!chrome) throw new Error("no Chrome found: set CHROME_PATH");

const show = join(mkdtempSync(join(tmpdir(), "mazzalab-e2e-")), "Show.mazzalab");
// The example plugin, sealed the way `mazzalab plugin seal` does it (the
// SHA-256 of each file in the manifest), beside the show.
const pluginDir = join(show, "..", "plugins", "hello");
cpSync(join(root, "examples/plugins/hello"), pluginDir, { recursive: true });
const manifest = JSON.parse(readFileSync(join(pluginDir, "plugin.json"), "utf8"));
manifest.files = { "ui/index.html": createHash("sha256").update(readFileSync(join(pluginDir, "ui/index.html"))).digest("hex") };
writeFileSync(join(pluginDir, "plugin.json"), JSON.stringify(manifest, null, 2));
const server = spawn(
  serverBin,
  [show, "--bind", "127.0.0.1", "--osc-port", String(port + 1), "--udp-reply-port", String(port + 2), "--http-port", String(port), "--ui-dir", uiDir, "--no-audio", "--no-announce"],
  { stdio: "ignore" },
);
const base = `http://127.0.0.1:${port}`;

async function ready() {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    try {
      if ((await fetch(`${base}/api/access`)).ok) return;
    } catch {
      /* not up yet */
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error("the server did not come up");
}

/** Every cue of the show as the server has it. */
async function cues() {
  const snapshot = await (await fetch(`${base}/api/snapshot`)).json();
  const lists = snapshot.workspace?.cue_lists ?? snapshot.cue_lists ?? [];
  return lists.flatMap((list) => list.cues ?? []);
}

async function eventually(check, what) {
  for (let attempt = 0; attempt < 50; attempt += 1) {
    const found = await check();
    if (found) return found;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  fail(`never saw ${what}`);
  return null;
}

let browser;
try {
  await ready();
  browser = await chromium.launch({ executablePath: chrome, headless: true });
  const page = await browser.newPage({ viewport: { width: 1500, height: 900 }, locale: "en-US" });
  const problems = [];
  page.on("pageerror", (error) => problems.push(error.message));
  page.on("console", (message) => message.type() === "error" && problems.push(message.text()));
  await page.goto(base);
  await page.waitForSelector('button[data-type="script"]');

  // A Script cue: type a script, and it is kept.
  await page.click('button[data-type="script"]');
  await page.getByRole("tab", { name: "Script", exact: true }).click();
  const editor = page.locator("textarea.code");
  await editor.waitFor({ timeout: 5000 }).catch(async (error) => {
    if (process.env.MAZZALAB_E2E_SHOT) await page.screenshot({ path: process.env.MAZZALAB_E2E_SHOT });
    throw error;
  });
  const source = "if mazzalab.running('1') then\n  mazzalab.stop('1')\nend\nmazzalab.start('2')";
  await editor.fill(source);
  await editor.blur();
  const script = await eventually(async () => (await cues()).find((cue) => cue.type === "script" && cue.source === source), "the script in the show");
  if (script && script.language !== "lua") fail(`the script's language is ${script.language}`);

  // A Light cue: hold the look.
  await page.click('button[data-type="light"]');
  await page.getByRole("tab", { name: "Light", exact: true }).click();
  await page.getByLabel("Hold the look").click();
  await eventually(async () => (await cues()).find((cue) => cue.type === "light" && cue.hold === true), "the held light cue in the show");

  // A Video cue: an effect on its picture is kept, and the Light cue is selected again.
  await page.click('button[data-type="video"]');
  await page.getByRole("tab", { name: "Video", exact: true }).click();
  await page.getByLabel("Add an effect…").selectOption("blur");
  await eventually(async () => (await cues()).find((cue) => cue.type === "video" && cue.effects?.[0]?.kind === "blur"), "the blur in the video cue");
  await page.locator("tr", { hasText: "Light" }).first().click();

  // Presence: another client sees this one's name and the cue it has open.
  const watcher = new WebSocket(`ws://127.0.0.1:${port}/ws`);
  const heard = [];
  watcher.onopen = () => watcher.send(JSON.stringify({ type: "presence", id: 1 }));
  watcher.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.type === "presence") heard.push(message);
  };
  await eventually(async () => heard.some((message) => message.peers.length === 2), "a second client listed");
  await page.getByTitle("Settings").click();
  await page.getByLabel("Your name").fill("Anna");
  await page.getByLabel("Your name").blur();
  await eventually(async () => heard.at(-1)?.peers.some((peer) => peer.name === "Anna" && peer.editing), "Anna and her open cue seen by the other client");
  await page.keyboard.press("Escape");
  watcher.close();

  // A plugin's panel: it sees the show, and is refused when it presses GO,
  // being unsigned. It runs in a sandbox, apart from the page.
  const panel = page.frameLocator('iframe[title="Hello panel: Hello"]');
  await panel.getByText(/The show has \d+ cues/).waitFor({ timeout: 5000 });
  await panel.getByRole("button", { name: "GO" }).click();
  await panel.getByText(/Refused: this plugin may not control the show/).waitFor({ timeout: 5000 });
  const sandbox = await page.locator('iframe[title="Hello panel: Hello"]').getAttribute("sandbox");
  if (sandbox !== "allow-scripts") fail(`the plugin frame's sandbox is ${sandbox}`);

  // Locking: nobody can change the show until it is unlocked again.
  const access = async () => (await fetch(`${base}/api/access`)).json();
  await page.getByTitle("Lock the show against changes by everyone").click();
  await eventually(async () => (await access()).locked === "Anna" && (await access()).edit === false, "the show locked by Anna");
  await page.getByTitle(/Locked by Anna/).click();
  await eventually(async () => (await access()).locked === null && (await access()).edit === true, "the show unlocked");
  await page.getByRole("button", { name: "Edit", exact: true }).waitFor({ timeout: 5000 });

  // A locked cue cannot be changed, and the inspector goes still.
  await page.getByTitle("Lock the cue: nobody can change, move or delete it").click();
  await eventually(async () => (await cues()).some((cue) => cue.locked === true), "a cue locked");
  await page.getByTitle("Unlock the cue").waitFor({ timeout: 5000 });
  if ((await page.locator(".inspector-body").getAttribute("disabled")) === null) fail("the inspector of a locked cue can still be edited");
  await page.getByTitle("Unlock the cue").click();
  await eventually(async () => (await cues()).every((cue) => cue.locked !== true), "the cue unlocked");

  // The programmer: with a DMX output, a line runs at once and can be recorded into the selected Light cue.
  const settings = (await (await fetch(`${base}/api/snapshot`)).json()).workspace.settings;
  settings.dmx_outputs = [{ universe: 1, protocol: "art_net", host: "127.0.0.1:6454", net_universe: 0 }];
  settings.fixtures = [
    { name: "Wash L", address: 1, x: 25, y: 30 },
    { name: "Wash R", address: 2, x: 75, y: 30 },
    { name: "Par", address: 10, parameters: ["intensity", "red", "green", "blue"], x: 50, y: 65 },
  ];
  await fetch(`${base}/api/command`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ command: "update_settings", settings }) });
  const line = page.getByLabel("Programmer line");
  await line.waitFor({ timeout: 5000 });
  await line.fill("1 thru 3 @ 50");
  await line.press("Enter");
  await page.locator(".dmx-grid").getByText("50", { exact: true }).first().waitFor({ timeout: 5000 });
  await page.getByRole("button", { name: "Record into the selected Light cue" }).click();
  await eventually(async () => (await cues()).find((cue) => cue.type === "light" && cue.commands?.includes("1 thru 3 @ 50")), "the recorded line in the Light cue");
  if (process.env.MAZZALAB_E2E_SHOT) await page.screenshot({ path: process.env.MAZZALAB_E2E_SHOT.replace(/\.png$/, "-programmer.png") });

  // The stage view: a fixture is lit as the DMX says, and can be dragged where it stands.
  await line.fill("par @ #ff8000");
  await line.press("Enter");
  const lamp = page.locator(".stage-view .stage-fixture").nth(2).locator(".stage-lamp");
  await eventually(async () => (await lamp.getAttribute("fill")) === "rgb(255, 128, 0)", "the Par lit orange on the stage view");
  const moved = page.locator(".stage-view .stage-fixture").first();
  const at = await moved.boundingBox();
  const view = await page.locator(".stage-view").boundingBox();
  if (!at || !view) throw new Error("the stage view has no size");
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
  await page.mouse.down();
  await page.mouse.move(view.x + view.width * 0.1, view.y + view.height * 0.8, { steps: 4 });
  await page.mouse.up();
  await eventually(async () => {
    const fixture = (await (await fetch(`${base}/api/snapshot`)).json()).workspace.settings.fixtures.find((f) => f.name === "Wash L");
    return fixture.x >= 8 && fixture.x <= 12 && fixture.y >= 78 && fixture.y <= 82;
  }, "Wash L dragged to its new place");
  if (process.env.MAZZALAB_E2E_SHOT) await page.screenshot({ path: process.env.MAZZALAB_E2E_SHOT.replace(/\.png$/, "-stage.png") });

  // The audio settings: name an output channel and put a limiter on the mix.
  await page.locator(".audio-panel").getByTitle("Audio").click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByRole("button", { name: "Audio", exact: true }).click();
  await dialog.getByRole("button", { name: "Limiter" }).click();
  const audio = async () => (await (await fetch(`${base}/api/snapshot`)).json()).workspace?.settings?.audio;
  await eventually(async () => (await audio())?.effects?.some((effect) => effect.type === "limiter" && effect.ceiling_db === -1), "the limiter in the show");
  const name = dialog.getByLabel("Name 1", { exact: true });
  await name.fill("Front left");
  await name.blur();
  await eventually(async () => (await audio())?.channels?.[0]?.name === "Front left", "the channel's name in the show");
  await dialog.getByLabel("Mute 1", { exact: true }).click();
  await eventually(async () => (await audio())?.channels?.[0]?.mute === true, "the muted channel in the show");

  // The room: two speakers, one dragged where it should stand.
  await dialog.getByRole("button", { name: "Add a speaker" }).click();
  await dialog.getByRole("button", { name: "Add a speaker" }).click();
  await eventually(async () => (await audio())?.room?.speakers?.length === 2, "two speakers in the room");
  const across = dialog.getByLabel("Across (m)", { exact: true }).first();
  await across.fill("-3");
  await across.blur();
  await eventually(async () => (await audio())?.room?.speakers?.[0]?.x === -300, "the speaker moved by its field");
  const roomView = dialog.locator(".room-view");
  await roomView.scrollIntoViewIfNeeded();
  const roomBox = await roomView.boundingBox();
  await roomView.locator(".room-speaker").nth(1).dragTo(roomView, { targetPosition: { x: roomBox.width * 0.9, y: roomBox.height * 0.2 }, steps: 6 });
  await eventually(async () => {
    const speaker = (await audio())?.room?.speakers?.[1];
    return speaker && speaker.x > 250 && speaker.y < 200 && speaker.y > 50;
  }, "the second speaker dragged to the front right");
  if (process.env.MAZZALAB_E2E_SHOT) await page.screenshot({ path: process.env.MAZZALAB_E2E_SHOT });

  if (problems.length > 0) fail(`the page reported errors:\n${problems.join("\n")}`);
  if (process.exitCode !== 1) console.log("e2e: ok");
} catch (error) {
  fail(error.stack ?? String(error));
} finally {
  await browser?.close();
  server.kill();
}
