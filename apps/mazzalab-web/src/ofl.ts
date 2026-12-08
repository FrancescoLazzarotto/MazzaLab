/**
 * Fixtures from the Open Fixture Library (open-fixture-library.org): its JSON
 * file for a fixture lists the channels it has and, per mode, which of them
 * come in which order. What matters here is the name each channel goes by in
 * a Light cue (`intensity`, `red`, `pan`...) and the order.
 */

export interface OflMode {
  name: string;
  /** The parameter of each channel, in order from the first address. */
  parameters: string[];
}

export interface OflFixture {
  name: string;
  modes: OflMode[];
}

/** Why a file could not be read, as a key for the interface to word. */
export class OflError extends Error {
  constructor(readonly reason: "invalid" | "matrix") {
    super(reason);
  }
}

interface Capability {
  type?: string;
  color?: string;
}

interface ChannelDefinition {
  capability?: Capability;
  capabilities?: Capability[];
  fineChannelAliases?: string[];
}

const COLORS = /([a-z])([A-Z])/g;

/** The names a capability type goes by in a show, where it is not just the channel's own name. */
function parameterOfCapability(capability: Capability): string | null {
  switch (capability.type) {
    case "Intensity":
      return "intensity";
    case "ColorIntensity":
      return capability.color ? capability.color.replace(COLORS, "$1 $2").toLowerCase() : null;
    case "Pan":
    case "PanContinuous":
      return "pan";
    case "Tilt":
    case "TiltContinuous":
      return "tilt";
    case "Zoom":
      return "zoom";
    case "Focus":
      return "focus";
    case "Iris":
      return "iris";
    case "ShutterStrobe":
      return "strobe";
    default:
      return null;
  }
}

/** What a channel is called in a show: by what it does when that is one thing, else by its own name. */
export function parameterOf(channel: string, definition: ChannelDefinition | undefined): string {
  const capabilities = (definition?.capabilities ?? (definition?.capability ? [definition.capability] : [])).filter((capability) => capability.type !== "NoFunction");
  const names = new Set(capabilities.map((capability) => parameterOfCapability(capability)));
  const only = names.size === 1 ? [...names][0] : null;
  return only ?? channel.trim().toLowerCase();
}

const FINE = ["fine", "ultra fine"];

/** Reads the JSON of a fixture of the Open Fixture Library. */
export function parseOflFixture(text: string): OflFixture {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    throw new OflError("invalid");
  }
  const fixture = data as { name?: unknown; availableChannels?: Record<string, ChannelDefinition>; modes?: { name?: unknown; channels?: unknown }[] };
  if (typeof fixture !== "object" || fixture === null || typeof fixture.name !== "string" || !Array.isArray(fixture.modes) || fixture.modes.length === 0) {
    throw new OflError("invalid");
  }
  const available = fixture.availableChannels ?? {};
  // A fine channel goes by the name of its coarse one.
  const names = new Map<string, string>();
  for (const [channel, definition] of Object.entries(available)) {
    const parameter = parameterOf(channel, definition);
    names.set(channel, parameter);
    (definition.fineChannelAliases ?? []).forEach((alias, index) => names.set(alias, `${parameter} ${FINE[index] ?? `fine ${index + 1}`}`));
  }
  const modes = fixture.modes.map((mode, index) => {
    if (!Array.isArray(mode.channels)) throw new OflError("invalid");
    const parameters = mode.channels.map((channel: unknown) => {
      if (channel === null) return "unused";
      // Matrix fixtures list their cells in a way that is not read yet.
      if (typeof channel !== "string") throw new OflError("matrix");
      return names.get(channel) ?? channel.trim().toLowerCase();
    });
    return { name: typeof mode.name === "string" && mode.name ? mode.name : `Mode ${index + 1}`, parameters };
  });
  return { name: fixture.name, modes };
}
