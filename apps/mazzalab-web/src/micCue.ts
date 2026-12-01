import type { AudioCue, Cue, InputDevice, Matrix } from "./api/types";
import { defaultMatrix } from "./cues";

type Mic = Extract<Cue, { type: "mic" }>;

/** Channels typed as `1, 2` or `1-4` (counted from 1): sorted, each once; anything else is left out. */
export function parseChannels(text: string): number[] {
  const found = new Set<number>();
  for (const part of text.split(/[,;\s]+/).filter(Boolean)) {
    const range = /^(\d+)-(\d+)$/.exec(part);
    const [from, to] = range ? [Number(range[1]), Number(range[2])] : /^\d+$/.test(part) ? [Number(part), Number(part)] : [0, -1];
    for (let channel = Math.max(1, from); channel <= Math.min(to, 64); channel++) found.add(channel);
  }
  return [...found].sort((a, b) => a - b);
}

/** Channels as they are typed: runs written `1-4`. */
export function formatChannels(channels: readonly number[]): string {
  const sorted = [...new Set(channels)].sort((a, b) => a - b);
  const parts: string[] = [];
  for (let at = 0; at < sorted.length; ) {
    let end = at;
    while (end + 1 < sorted.length && sorted[end + 1] === sorted[end] + 1) end++;
    parts.push(end - at >= 2 ? `${sorted[at]}-${sorted[end]}` : sorted.slice(at, end + 1).join(", "));
    at = end + 1;
  }
  return parts.join(", ");
}

/** The channels a Mic cue takes: the ones listed, or the first. */
export function takenChannels(cue: Pick<Mic, "channels">): number[] {
  return cue.channels && cue.channels.length > 0 ? cue.channels : [1];
}

/** Channels that the device does not have, if its size is known. */
export function missingChannels(channels: readonly number[], device: InputDevice | undefined): number[] {
  return device ? channels.filter((channel) => channel > device.max_channels) : [];
}

/**
 * The cue dressed as an audio cue with one file channel per channel taken,
 * which is what the matrix editor edits.
 */
export function asAudioCue(cue: Mic): AudioCue & { id: string; type: "audio" } {
  return { id: cue.id, type: "audio", matrix: cue.matrix, media_channels: takenChannels(cue).length } as AudioCue & { id: string; type: "audio" };
}

/** The routing a Mic cue starts from when custom routing is switched on: what it plays with by default, so that nothing jumps. */
export function startingMicMatrix(taken: number, outputs: number): Matrix {
  return defaultMatrix(Math.max(1, taken), outputs);
}

/** A line for the cue list's target column: the channels, and the input when one is chosen. */
export function micSummary(cue: Mic, devices?: readonly InputDevice[]): string {
  const channels = `ch ${formatChannels(takenChannels(cue))}`;
  if (!cue.device) return channels;
  const name = devices?.find((device) => device.id === cue.device)?.name ?? cue.device;
  return `${channels} · ${name}`;
}
