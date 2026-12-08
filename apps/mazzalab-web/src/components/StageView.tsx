import { useRef, useState } from "react";
import type { DmxLevel, Fixture } from "../api/types";
import { useI18n } from "../i18n";
import { glowOf, levelMap, stagePosition } from "../lightStage";

/** The stage seen from above, with each patched fixture lit as the DMX says; they can be dragged where they stand. */
export function StageView({ fixtures, levels, onMove }: { fixtures: Fixture[]; levels: DmxLevel[]; onMove?: (name: string, x: number, y: number) => void }) {
  const { t } = useI18n();
  const box = useRef<SVGSVGElement>(null);
  const [dragging, setDragging] = useState<{ name: string; x: number; y: number } | null>(null);
  const map = levelMap(levels);
  const place = (event: React.PointerEvent) => {
    const rect = box.current?.getBoundingClientRect();
    if (!rect || rect.width === 0 || rect.height === 0) return null;
    return { x: ((event.clientX - rect.left) / rect.width) * 100, y: ((event.clientY - rect.top) / rect.height) * 100 };
  };
  return (
    <svg ref={box} className="stage-view" viewBox="0 0 100 60" preserveAspectRatio="none" role="img" aria-label={t("dmx.stage")}>
      <rect className="stage-floor" x="0.5" y="0.5" width="99" height="59" rx="1.5" />
      <line className="stage-edge" x1="8" y1="57" x2="92" y2="57" />
      {fixtures.map((fixture, index) => {
        const home = stagePosition(fixture, index, fixtures.length);
        const at = dragging?.name === fixture.name ? dragging : home;
        const glow = glowOf(fixture, map);
        const colour = `rgb(${glow.red}, ${glow.green}, ${glow.blue})`;
        return (
          <g
            key={fixture.name}
            className={onMove ? "stage-fixture movable" : "stage-fixture"}
            transform={`translate(${at.x} ${(at.y / 100) * 60})`}
            onPointerDown={(event) => {
              if (!onMove) return;
              event.currentTarget.setPointerCapture(event.pointerId);
              setDragging({ name: fixture.name, ...home });
            }}
            onPointerMove={(event) => {
              const next = dragging?.name === fixture.name ? place(event) : null;
              if (next) setDragging({ name: fixture.name, ...next });
            }}
            onPointerUp={() => {
              if (dragging?.name === fixture.name) onMove?.(fixture.name, dragging.x, dragging.y);
              setDragging(null);
            }}
          >
            <title>{fixture.name}</title>
            <circle className="stage-halo" r={2.6 + glow.brightness * 5} fill={colour} opacity={glow.brightness * 0.45} />
            <circle className="stage-lamp" r="2.2" fill={colour} fillOpacity={0.15 + glow.brightness * 0.85} />
          </g>
        );
      })}
    </svg>
  );
}
