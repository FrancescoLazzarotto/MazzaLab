/**
 * The lines of a Light cue after recording `lines` into it: they follow the
 * ones it has, and a line the cue already ends with is not written twice.
 */
export function recordLines(existing: string[], lines: string[]): string[] {
  const out = [...existing];
  for (const line of lines.map((text) => text.trim()).filter(Boolean)) {
    if (out.at(-1)?.trim() !== line) out.push(line);
  }
  return out;
}
