import { deflateRawSync } from "node:zlib";
import { describe, expect, it } from "vitest";
import { parseGdtfDescription, parseGdtfFile, parseXml, unzipEntry } from "./gdtf";
import { OflError } from "./ofl";

const DESCRIPTION = `<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <!-- a comment -->
  <FixtureType Name="Spot &amp; Wash" Manufacturer="Acme" LongName="Acme Spot">
    <DMXModes>
      <DMXMode Name="Standard" Geometry="Body">
        <DMXChannels>
          <DMXChannel DMXBreak="1" Offset="1" Geometry="Body"><LogicalChannel Attribute="Dimmer"/></DMXChannel>
          <DMXChannel DMXBreak="1" Offset="2,3" Geometry="Body"><LogicalChannel Attribute="Pan"/></DMXChannel>
          <DMXChannel DMXBreak="1" Offset="5" Geometry="Body"><LogicalChannel Attribute="ColorAdd_R"/></DMXChannel>
          <DMXChannel DMXBreak="1" Offset="None" Geometry="Body"><LogicalChannel Attribute="Virtual"/></DMXChannel>
          <DMXChannel DMXBreak="2" Offset="1" Geometry="Other"><LogicalChannel Attribute="Gobo1"/></DMXChannel>
        </DMXChannels>
      </DMXMode>
      <DMXMode Name="Matrix">
        <DMXChannels>
          <DMXChannel DMXBreak="1" Offset="1" Geometry="Cell1"><LogicalChannel Attribute="Dimmer"/></DMXChannel>
          <DMXChannel DMXBreak="1" Offset="2" Geometry="Cell2"><LogicalChannel Attribute="Dimmer"/></DMXChannel>
        </DMXChannels>
      </DMXMode>
    </DMXModes>
  </FixtureType>
</GDTF>`;

function crc32(data: Uint8Array): number {
  let crc = ~0;
  for (const byte of data) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
  }
  return ~crc >>> 0;
}

/** A zip with one file, stored (method 0) or deflated (8). */
function zip(name: string, content: string, method: 0 | 8): Uint8Array {
  const raw = new TextEncoder().encode(content);
  const data = method === 8 ? new Uint8Array(deflateRawSync(raw)) : raw;
  const label = new TextEncoder().encode(name);
  const local = new Uint8Array(30 + label.length);
  const l = new DataView(local.buffer);
  l.setUint32(0, 0x04034b50, true);
  l.setUint16(8, method, true);
  l.setUint32(14, crc32(raw), true);
  l.setUint32(18, data.length, true);
  l.setUint32(22, raw.length, true);
  l.setUint16(26, label.length, true);
  local.set(label, 30);
  const central = new Uint8Array(46 + label.length);
  const c = new DataView(central.buffer);
  c.setUint32(0, 0x02014b50, true);
  c.setUint16(10, method, true);
  c.setUint32(16, crc32(raw), true);
  c.setUint32(20, data.length, true);
  c.setUint32(24, raw.length, true);
  c.setUint16(28, label.length, true);
  c.setUint32(42, 0, true);
  central.set(label, 46);
  const end = new Uint8Array(22);
  const e = new DataView(end.buffer);
  e.setUint32(0, 0x06054b50, true);
  e.setUint16(8, 1, true);
  e.setUint16(10, 1, true);
  e.setUint32(12, central.length, true);
  e.setUint32(16, local.length + data.length, true);
  return Uint8Array.from([...local, ...data, ...central, ...end]);
}

describe("gdtf", () => {
  it("reads elements, attributes and entities", () => {
    const root = parseXml(DESCRIPTION);
    const type = root.children[0].children[0];
    expect(type.name).toBe("FixtureType");
    expect(type.attributes.Name).toBe("Spot & Wash");
  });

  it("lists the attribute at each address, with fine channels, for each mode", () => {
    // The mode with the same attribute twice is a matrix, which is left out.
    const fixture = parseGdtfDescription(DESCRIPTION);
    const onlyMatrix = DESCRIPTION.replace(/<DMXMode Name="Standard"[^]*?<\/DMXMode>/, "");
    expect(() => parseGdtfDescription(onlyMatrix)).toThrow(expect.objectContaining({ reason: "matrix" }));
    expect(fixture.name).toBe("Acme Spot & Wash");
    expect(fixture.modes).toEqual([{ name: "Standard", parameters: ["intensity", "pan", "pan fine", "unused", "red"] }]);
  });

  it("rejects what is not a fixture description", () => {
    expect(() => parseGdtfDescription("<nope/>")).toThrow(OflError);
  });

  it("reads description.xml out of a stored or a deflated zip", async () => {
    const xml = DESCRIPTION.replace(/<DMXMode Name="Matrix">[^]*?<\/DMXMode>/, "");
    for (const method of [0, 8] as const) {
      const fixture = await parseGdtfFile(zip("description.xml", xml, method));
      expect(fixture.modes[0].parameters[0]).toBe("intensity");
    }
    expect(await unzipEntry(zip("other.txt", "x", 0), "description.xml")).toBeNull();
    await expect(parseGdtfFile(new Uint8Array([1, 2, 3]))).rejects.toThrow(OflError);
  });
});
