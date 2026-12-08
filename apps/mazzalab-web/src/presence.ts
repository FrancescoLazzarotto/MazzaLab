import type { Id, Peer } from "./api/types";

/** The others connected: everyone but this client. */
export function othersOf(peers: Peer[], you: number | null): Peer[] {
  return peers.filter((peer) => peer.id !== you);
}

/** The names of the others who have each cue open for editing. */
export function editorsByCue(peers: Peer[], you: number | null): Map<Id, string[]> {
  const found = new Map<Id, string[]>();
  for (const peer of othersOf(peers, you)) {
    if (!peer.editing) continue;
    found.set(peer.editing, [...(found.get(peer.editing) ?? []), peer.name]);
  }
  return found;
}

/** One or two letters to stand for a name. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "?";
  const letters = words.length === 1 ? Array.from(words[0]).slice(0, 2) : [Array.from(words[0])[0], Array.from(words[1])[0]];
  return letters.join("").toUpperCase();
}

/** A name as it may be kept: trimmed and not longer than the server keeps. */
export function cleanName(name: unknown): string {
  return typeof name === "string" ? Array.from(name.trim()).slice(0, 32).join("") : "";
}
