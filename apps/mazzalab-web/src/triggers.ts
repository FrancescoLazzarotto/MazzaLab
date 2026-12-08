import type { Weekday } from "./api/types";

/** The days of the week, Monday first. */
export const WEEKDAYS: Weekday[] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

/**
 * A time of day as typed, `19.30`, `7:5` or `07:05:09`, written the way
 * show files keep it (`HH:MM` or `HH:MM:SS`); `null` if it is not a time.
 */
export function normalizeClockTime(text: string): string | null {
  const parts = text.trim().split(/[:.]/);
  if (parts.length < 2 || parts.length > 3 || parts.some((part) => !/^\d{1,2}$/.test(part))) return null;
  const [hours, minutes, seconds] = parts.map(Number);
  if (hours > 23 || minutes > 59 || (seconds ?? 0) > 59) return null;
  const two = (value: number) => String(value).padStart(2, "0");
  return parts.length === 3 ? `${two(hours)}:${two(minutes)}:${two(seconds)}` : `${two(hours)}:${two(minutes)}`;
}

/**
 * A date as typed, `2026-12-10` or day first with dots or slashes
 * (`10.12.2026`, `10/12/2026`), written the way show files keep it
 * (`YYYY-MM-DD`); `null` if it is not a date that exists.
 */
export function normalizeDate(text: string): string | null {
  const typed = text.trim();
  const match = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(typed) ?? /^(\d{1,2})[./](\d{1,2})[./](\d{4})$/.exec(typed);
  if (!match) return null;
  const [year, month, day] = (match[1].length === 4 ? [match[1], match[2], match[3]] : [match[3], match[2], match[1]]).map(Number);
  const real = new Date(Date.UTC(year, month - 1, day));
  if (real.getUTCFullYear() !== year || real.getUTCMonth() !== month - 1 || real.getUTCDate() !== day) return null;
  const two = (value: number) => String(value).padStart(2, "0");
  return `${String(year).padStart(4, "0")}-${two(month)}-${two(day)}`;
}

/**
 * The days a wall clock trigger is on after clicking `day`: clicking a day
 * it is on takes it off, and the other way round. Every day is written as
 * none named; the last day cannot be taken off.
 */
export function toggleWeekday(days: Weekday[] | undefined, day: Weekday): Weekday[] | undefined {
  const current = days && days.length > 0 ? days : WEEKDAYS;
  const next = current.includes(day) ? current.filter((other) => other !== day) : WEEKDAYS.filter((other) => other === day || current.includes(other));
  if (next.length === 0) return days;
  return next.length === WEEKDAYS.length ? undefined : next;
}
