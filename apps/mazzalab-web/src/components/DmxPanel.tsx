import type { CSSProperties } from "react";
import type { DmxLevel, Fixture } from "../api/types";
import { useI18n } from "../i18n";
import { Programmer } from "./Programmer";
import { StageView } from "./StageView";

/** How many lit slots are drawn before the rest is summed up. */
const SHOWN = 96;

/** `7` in universe 1, `2/7` elsewhere, the way light cues name slots. */
export function slotName(universe: number, address: number): string {
  return universe === 1 ? String(address) : `${universe}/${address}`;
}

/** A DMX value as the percentage an operator would type. */
export function percent(value: number): number {
  return Math.round((value / 255) * 100);
}

/** The DMX slots that are lit right now, each with its level. */
export function DmxPanel({
  levels,
  labels,
  fixtures = [],
  onMove,
  programmer,
}: {
  levels: DmxLevel[];
  labels: Map<string, string>;
  /** The patched fixtures, drawn on a stage view; `onMove` lets them be dragged. */
  fixtures?: Fixture[];
  onMove?: (name: string, x: number, y: number) => void;
  /** Light commands to try now; absent when the operator cannot control the show. */
  programmer?: { run: (line: string, fade: number) => Promise<void>; record: ((lines: string[]) => void) | null };
}) {
  const { t } = useI18n();
  return (
    <section className="panel dmx-panel">
      <h2>
        {t("dmx.title")}
        {levels.length > 0 && <span className="count">{levels.length}</span>}
      </h2>
      {fixtures.length > 0 && <StageView fixtures={fixtures} levels={levels} onMove={onMove} />}
      {levels.length === 0 ? (
        <p className="placeholder">{t("dmx.dark")}</p>
      ) : (
        <div className="dmx-grid">
          {levels.slice(0, SHOWN).map(([universe, address, value]) => {
            const fixture = labels.get(`${universe}/${address}`);
            return (
              <span
                key={`${universe}/${address}`}
                className={fixture ? "dmx-slot patched" : "dmx-slot"}
                style={
                  { "--level": `${(value / 255) * 100}%` } as CSSProperties
                }
                title={`${fixture ? `${fixture} · ` : ""}${slotName(universe, address)} @ ${percent(value)}%`}
              >
                <span className="dmx-address">
                  {slotName(universe, address)}
                </span>
                <span className="dmx-value">{percent(value)}</span>
              </span>
            );
          })}
          {levels.length > SHOWN && (
            <span className="dmx-more">+{levels.length - SHOWN}</span>
          )}
        </div>
      )}
      {programmer && <Programmer run={programmer.run} record={programmer.record} />}
    </section>
  );
}
