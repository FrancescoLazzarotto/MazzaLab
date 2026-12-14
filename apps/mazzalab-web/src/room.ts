import type { Placement, Room, Speaker } from "./api/types";

/** The view of a room: centimetres from the seat that the picture shows, each way. */
export interface Extent {
  /** Half the width shown. */
  x: number;
  /** Half the height shown. */
  y: number;
}

/** How far the picture reaches round the seat: everything in the room and the sound, with a margin, in steps of a metre and never under 4 m by 3 m. */
export function extentOf(room: Room | undefined, placement?: Placement, path: Placement[] = []): Extent {
  const xs = [...(room?.speakers ?? []).map((speaker) => Math.abs(speaker.x)), Math.abs(placement?.x ?? 0), ...path.map((point) => Math.abs(point.x))];
  const ys = [...(room?.speakers ?? []).map((speaker) => Math.abs(speaker.y)), Math.abs(placement?.y ?? 0), ...path.map((point) => Math.abs(point.y))];
  const round = (value: number, least: number) => Math.max(least, Math.ceil((value * 1.25) / 100) * 100);
  const x = round(Math.max(...xs), 400);
  const y = round(Math.max(...ys), 300);
  // Keep the picture's proportions, so that distances look as they are.
  const ratio = 4 / 3;
  return x / y > ratio ? { x, y: Math.ceil(x / ratio / 100) * 100 } : { x: Math.ceil(y * ratio / 100) * 100, y };
}

/** A point of the picture (0 to 1 across, 0 to 1 down) in centimetres; the stage is at the top. */
export function fromPicture(extent: Extent, across: number, down: number): { x: number; y: number } {
  const clamp = (value: number) => Math.min(1, Math.max(0, value));
  return {
    x: Math.round(((clamp(across) * 2 - 1) * extent.x) / 5) * 5,
    y: Math.round(((1 - clamp(down) * 2) * extent.y) / 5) * 5,
  };
}

/** A place in centimetres as a point of the picture, in the same unit as the extent doubled: x in [0, 2 * extent.x], y in [0, 2 * extent.y]. */
export function toPicture(extent: Extent, x: number, y: number): { x: number; y: number } {
  return { x: x + extent.x, y: extent.y - y };
}

/** A speaker name that no other has: `Speaker 3`. */
export function nextSpeakerName(speakers: Speaker[]): string {
  let number = speakers.length + 1;
  while (speakers.some((speaker) => speaker.name === `Speaker ${number}`)) number += 1;
  return `Speaker ${number}`;
}

/** The room with one more speaker, on the first output channel no speaker uses, in front of the seat. */
export function addSpeaker(room: Room | undefined, name?: string): Room {
  const speakers = room?.speakers ?? [];
  const used = new Set(speakers.map((speaker) => speaker.channel));
  let channel = 0;
  while (used.has(channel)) channel += 1;
  // New speakers stand in a row across the front, then on to the next.
  const column = speakers.length % 4;
  const speaker: Speaker = { name: name ?? nextSpeakerName(speakers), x: [-200, 200, -400, 400][column] ?? 0, y: 200, channel };
  return { ...room, speakers: [...speakers, speaker] };
}

/** The room with the speaker at `index` changed. */
export function changeSpeaker(room: Room, index: number, patch: Partial<Speaker>): Room {
  return { ...room, speakers: room.speakers.map((speaker, position) => (position === index ? { ...speaker, ...patch } : speaker)) };
}

/** The room without the speaker at `index`. */
export function removeSpeaker(room: Room, index: number): Room {
  return { ...room, speakers: room.speakers.filter((_, position) => position !== index) };
}

/** Centimetres as metres for a field: `3` or `2.5`. */
export function metres(centimetres: number): string {
  return String(Math.round(centimetres) / 100);
}

/** What a field of metres says, in whole centimetres, or undefined when it is not a number or is farther than 100 m. */
export function centimetres(text: string): number | undefined {
  const value = Number(text.trim().replace(",", "."));
  if (text.trim() === "" || !Number.isFinite(value) || Math.abs(value) > 100) return undefined;
  return Math.round(value * 100);
}

/** Whether the room can pan anything: it has a speaker. */
export function hasSpeakers(room: Room | undefined): room is Room {
  return (room?.speakers.length ?? 0) > 0;
}

/** The most points a path through the room has. */
export const MAX_PATH_POINTS = 32;

/** A path of two points across the front of the room, to start from. */
export function startingPath(from?: Placement): Placement[] {
  const start = from ?? { x: -200, y: 300 };
  return [start, { ...start, x: start.x + 400 }];
}

/** The path with a point added after the last, a metre and a half along. */
export function addPathPoint(path: Placement[]): Placement[] {
  if (path.length >= MAX_PATH_POINTS) return path;
  const last = path[path.length - 1] ?? { x: 0, y: 300 };
  return [...path, { ...last, x: last.x + 150 }];
}

export function changePathPoint(path: Placement[], index: number, patch: Partial<Placement>): Placement[] {
  return path.map((point, position) => (position === index ? { ...point, ...patch } : point));
}

/** The path without a point; a path keeps at least two, or it is no path. */
export function removePathPoint(path: Placement[], index: number): Placement[] {
  return path.length <= 2 ? path : path.filter((_, position) => position !== index);
}
