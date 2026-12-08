/**
 * Fixtures from a GDTF file (the open General Device Type Format): a zip with a
 * `description.xml` that lists, per DMX mode, which attribute sits on which
 * address. Read here as the Open Fixture Library files are: the name each
 * channel goes by in a Light cue, in order.
 */
import { OflError, type OflFixture, type OflMode } from "./ofl";

interface Element {
  name: string;
  attributes: Record<string, string>;
  children: Element[];
}

const UNESCAPE: Record<string, string> = { "&amp;": "&", "&lt;": "<", "&gt;": ">", "&quot;": '"', "&apos;": "'" };

/** The few XML features a GDTF description uses: elements and attributes. */
export function parseXml(text: string): Element {
  const root: Element = { name: "", attributes: {}, children: [] };
  const stack = [root];
  const tag = /<!--[^]*?-->|<!\[CDATA\[[^]*?\]\]>|<[?!][^>]*>|<(\/?)([A-Za-z_][\w.:-]*)((?:\s+[\w.:-]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>/g;
  const attribute = /([\w.:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
  for (let match = tag.exec(text); match; match = tag.exec(text)) {
    const [, closing, name, rest, selfClosing] = match;
    if (name === undefined) continue;
    if (closing) {
      if (stack.length > 1) stack.pop();
      continue;
    }
    const attributes: Record<string, string> = {};
    for (let found = attribute.exec(rest); found; found = attribute.exec(rest)) {
      attributes[found[1]] = (found[2] ?? found[3]).replace(/&(?:amp|lt|gt|quot|apos);/g, (entity) => UNESCAPE[entity]);
    }
    const element: Element = { name, attributes, children: [] };
    stack[stack.length - 1].children.push(element);
    if (!selfClosing) stack.push(element);
  }
  return root;
}

function find(element: Element, name: string): Element | undefined {
  return element.children.find((child) => child.name === name);
}

function findAll(element: Element, name: string): Element[] {
  return element.children.filter((child) => child.name === name);
}

/** The name a GDTF attribute goes by in a show. */
export function parameterOfAttribute(attribute: string): string {
  const known: Record<string, string> = {
    Dimmer: "intensity",
    Pan: "pan",
    Tilt: "tilt",
    ColorAdd_R: "red",
    ColorAdd_G: "green",
    ColorAdd_B: "blue",
    ColorAdd_W: "white",
    ColorAdd_C: "cyan",
    ColorAdd_M: "magenta",
    ColorAdd_Y: "yellow",
    ColorSub_C: "cyan",
    ColorSub_M: "magenta",
    ColorSub_Y: "yellow",
    Zoom: "zoom",
    Focus1: "focus",
    Iris: "iris",
    Shutter1: "strobe",
  };
  return known[attribute] ?? attribute.trim().toLowerCase();
}

const FINE = ["fine", "ultra fine"];

/** Reads the `description.xml` of a GDTF file. */
export function parseGdtfDescription(xml: string): OflFixture {
  const type = find(find(parseXml(xml), "GDTF") ?? { name: "", attributes: {}, children: [] }, "FixtureType");
  if (!type) throw new OflError("invalid");
  const modes: OflMode[] = [];
  let matrix = false;
  for (const mode of findAll(find(type, "DMXModes") ?? type, "DMXMode")) {
    const parameters: string[] = [];
    const coarse = new Set<string>();
    let cells = false;
    for (const channel of findAll(find(mode, "DMXChannels") ?? mode, "DMXChannel")) {
      const offsets = (channel.attributes.Offset ?? "").split(",").map((part) => Number.parseInt(part, 10));
      if (offsets.length === 0 || offsets.some((offset) => !Number.isInteger(offset) || offset < 1 || offset > 512)) continue;
      // Other breaks address other things, which are not read.
      const dmxBreak = channel.attributes.DMXBreak ?? "1";
      if (dmxBreak !== "1") continue;
      const logical = find(channel, "LogicalChannel");
      const attribute = logical?.attributes.Attribute ?? channel.attributes.Name ?? "";
      if (attribute === "") continue;
      const parameter = parameterOfAttribute(attribute);
      // The same thing on two geometries is a matrix of cells, not read yet: that mode is left out.
      if (coarse.has(parameter)) cells = true;
      coarse.add(parameter);
      offsets.forEach((offset, index) => {
        while (parameters.length < offset) parameters.push("unused");
        parameters[offset - 1] = index === 0 ? parameter : `${parameter} ${FINE[index - 1] ?? `fine ${index}`}`;
      });
    }
    if (cells) {
      matrix = true;
      continue;
    }
    if (parameters.length === 0) continue;
    modes.push({ name: mode.attributes.Name || `Mode ${modes.length + 1}`, parameters });
  }
  const name = [type.attributes.Manufacturer, type.attributes.Name ?? type.attributes.LongName].filter(Boolean).join(" ");
  if (modes.length === 0 && matrix) throw new OflError("matrix");
  if (modes.length === 0 || name === "") throw new OflError("invalid");
  return { name, modes };
}

const u16 = (view: DataView, at: number) => view.getUint16(at, true);
const u32 = (view: DataView, at: number) => view.getUint32(at, true);

/** One file of a zip, by its name. Reads what zips of GDTF use: stored or deflated. */
export async function unzipEntry(bytes: Uint8Array, wanted: string): Promise<Uint8Array | null> {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let end = bytes.length - 22;
  while (end >= 0 && u32(view, end) !== 0x06054b50) end--;
  if (end < 0) return null;
  let at = u32(view, end + 16);
  const count = u16(view, end + 10);
  const decoder = new TextDecoder();
  for (let index = 0; index < count && at + 46 <= bytes.length && u32(view, at) === 0x02014b50; index++) {
    const method = u16(view, at + 10);
    const compressed = u32(view, at + 20);
    const nameLength = u16(view, at + 28);
    const extraLength = u16(view, at + 30);
    const commentLength = u16(view, at + 32);
    const local = u32(view, at + 42);
    const name = decoder.decode(bytes.subarray(at + 46, at + 46 + nameLength));
    at += 46 + nameLength + extraLength + commentLength;
    if (name !== wanted) continue;
    if (local + 30 > bytes.length || u32(view, local) !== 0x04034b50) return null;
    const start = local + 30 + u16(view, local + 26) + u16(view, local + 28);
    const data = bytes.subarray(start, start + compressed);
    if (method === 0) return data;
    if (method !== 8) return null;
    const stream = new Blob([data as BlobPart]).stream().pipeThrough(new DecompressionStream("deflate-raw"));
    return new Uint8Array(await new Response(stream).arrayBuffer());
  }
  return null;
}

/** Reads a `.gdtf` file. */
export async function parseGdtfFile(bytes: Uint8Array): Promise<OflFixture> {
  let description: Uint8Array | null;
  try {
    description = await unzipEntry(bytes, "description.xml");
  } catch {
    throw new OflError("invalid");
  }
  if (!description) throw new OflError("invalid");
  return parseGdtfDescription(new TextDecoder().decode(description));
}
