import type { DmxLevel, Fixture } from "./api/types";
import { parametersOf } from "./fixtures";

/** How a fixture looks on the stage view: its colour as red, green and blue from 0 to 255, and how bright it is from 0 to 1. */
export interface Glow {
  red: number;
  green: number;
  blue: number;
  brightness: number;
}

/** The levels of the lit slots, by `universe/address`, from 0 to 1. */
export function levelMap(levels: DmxLevel[]): Map<string, number> {
  return new Map(levels.map(([universe, address, value]) => [`${universe}/${address}`, value / 255]));
}

/**
 * What a fixture shows: its red, green and blue where it has them (white
 * where it has none), as bright as its intensity channel says (full where it
 * has none, so a colour-only fixture shows its colour).
 */
export function glowOf(fixture: Fixture, levels: Map<string, number>): Glow {
  const parameters = parametersOf(fixture);
  const level = (name: string): number | null => {
    const index = parameters.indexOf(name);
    return index < 0 ? null : (levels.get(`${fixture.universe ?? 1}/${fixture.address + index}`) ?? 0);
  };
  const [red, green, blue] = [level("red"), level("green"), level("blue")];
  const colour = red !== null || green !== null || blue !== null;
  const intensity = level("intensity") ?? level("dimmer");
  const brightness = intensity ?? (colour ? Math.max(red ?? 0, green ?? 0, blue ?? 0) : 1);
  // With an intensity the colour is shown at full and the brightness carries the level.
  const peak = Math.max(red ?? 0, green ?? 0, blue ?? 0);
  const scale = intensity === null && colour && peak > 0 ? 1 / peak : 1;
  const channel = (value: number | null) => Math.min(255, Math.round((colour ? (value ?? 0) : 1) * scale * 255));
  return {
    red: channel(red),
    green: channel(green),
    blue: channel(blue),
    brightness: Math.max(0, Math.min(1, brightness)),
  };
}

/** Where a fixture stands on the stage view: where it was put, else in a row along the front. */
export function stagePosition(fixture: Fixture, index: number, count: number): { x: number; y: number } {
  if (fixture.x !== undefined && fixture.y !== undefined) return { x: fixture.x, y: fixture.y };
  return { x: ((index + 0.5) / Math.max(1, count)) * 100, y: 90 };
}

/** The fixtures with one moved to a place on the stage, kept inside it. */
export function moveFixture(fixtures: Fixture[], name: string, x: number, y: number): Fixture[] {
  const clamp = (value: number) => Math.max(0, Math.min(100, Math.round(value)));
  return fixtures.map((fixture) => (fixture.name === name ? { ...fixture, x: clamp(x), y: clamp(y) } : fixture));
}
