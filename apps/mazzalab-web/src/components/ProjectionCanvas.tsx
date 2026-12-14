import { useRef, type KeyboardEvent, type PointerEvent } from "react";
import { useI18n } from "../i18n";
import { MAX_MASKS, MAX_MASK_POINTS, MESH_SIZE, MIN_MASK_POINTS, meshOf, restOf, withMaskCorner, withMaskPoint, withNewMask, withPush, withoutMask, withoutMaskCorner, withoutMesh, type Point, type Projection } from "../projection";

// The output is drawn as a 16:9 box; a thousandth is this many units across and down.
const WIDTH = 1600;
const HEIGHT = 900;
const KEY_STEP = 5;
const x = (thousandths: number) => (thousandths * WIDTH) / 1000;
const y = (thousandths: number) => (thousandths * HEIGHT) / 1000;

/** What a handle of the canvas is: a point of the mesh, or a corner of a mask. */
type Handle = { kind: "mesh"; index: number } | { kind: "mask"; mask: number; corner: number };

/** The mesh and the masks of a native stage, drawn over its output so that a point can be dragged where it belongs. */
export function ProjectionCanvas({ projection, onChange }: { projection: Projection | undefined; onChange: (projection: Projection | undefined) => void }) {
  const { t } = useI18n();
  const svg = useRef<SVGSVGElement>(null);
  const mesh = meshOf(projection);
  const masks = projection?.masks ?? [];
  const pushed = mesh.map((push, index): Point => {
    const rest = restOf(index);
    return [rest[0] + push[0], rest[1] + push[1]];
  });

  /** A pointer's place on the output, in thousandths. */
  const place = (event: PointerEvent): Point => {
    const box = svg.current!.getBoundingClientRect();
    return [((event.clientX - box.left) / box.width) * 1000, ((event.clientY - box.top) / box.height) * 1000];
  };
  const move = (handle: Handle, to: Point) => {
    if (handle.kind === "mesh") {
      const rest = restOf(handle.index);
      onChange(withPush(projection, handle.index, [to[0] - rest[0], to[1] - rest[1]]));
    } else {
      onChange(withMaskPoint(projection, handle.mask, handle.corner, to));
    }
  };
  const where = (handle: Handle): Point => (handle.kind === "mesh" ? pushed[handle.index] : masks[handle.mask][handle.corner]);

  const drag = (handle: Handle) => ({
    onPointerDown: (event: PointerEvent<SVGCircleElement>) => {
      event.currentTarget.setPointerCapture(event.pointerId);
      event.currentTarget.focus();
    },
    onPointerMove: (event: PointerEvent<SVGCircleElement>) => {
      if (event.currentTarget.hasPointerCapture(event.pointerId)) move(handle, place(event));
    },
    onKeyDown: (event: KeyboardEvent<SVGCircleElement>) => {
      const arrows: Record<string, Point> = { ArrowLeft: [-KEY_STEP, 0], ArrowRight: [KEY_STEP, 0], ArrowUp: [0, -KEY_STEP], ArrowDown: [0, KEY_STEP] };
      const step = arrows[event.key];
      if (step) {
        event.preventDefault();
        const at = where(handle);
        move(handle, [at[0] + step[0] * (event.shiftKey ? 4 : 1), at[1] + step[1] * (event.shiftKey ? 4 : 1)]);
      } else if (handle.kind === "mask" && (event.key === "Delete" || event.key === "Backspace")) {
        event.preventDefault();
        onChange(withoutMaskCorner(projection, handle.mask, handle.corner));
      }
    },
  });

  const lines: string[] = [];
  for (let row = 0; row < MESH_SIZE; row++) {
    lines.push(pushed.slice(row * MESH_SIZE, (row + 1) * MESH_SIZE).map((p) => `${x(p[0])},${y(p[1])}`).join(" "));
    lines.push(Array.from({ length: MESH_SIZE }, (_, i) => pushed[i * MESH_SIZE + row]).map((p) => `${x(p[0])},${y(p[1])}`).join(" "));
  }

  return (
    <div className="projection-canvas">
      <svg ref={svg} viewBox={`0 0 ${WIDTH} ${HEIGHT}`} role="group" aria-label={t("projection.canvas")}>
        <rect className="projection-output" x={0} y={0} width={WIDTH} height={HEIGHT} />
        {lines.map((points, i) => (
          <polyline key={i} className="projection-mesh-line" points={points} />
        ))}
        {masks.map((shape, m) => (
          <polygon key={m} className="projection-mask" points={shape.map((p) => `${x(p[0])},${y(p[1])}`).join(" ")} />
        ))}
        {pushed.map((p, index) => (
          <circle key={index} className="projection-handle mesh" cx={x(p[0])} cy={y(p[1])} r={12} tabIndex={0} role="slider" aria-label={t("projection.meshPoint").replace("{n}", String(index + 1))} aria-valuetext={`${Math.round(p[0]) / 10}%, ${Math.round(p[1]) / 10}%`} {...drag({ kind: "mesh", index })} />
        ))}
        {masks.map((shape, m) =>
          shape.map((p, corner) => (
            <circle key={`${m}.${corner}`} className="projection-handle mask" cx={x(p[0])} cy={y(p[1])} r={12} tabIndex={0} role="slider" aria-label={t("projection.maskCorner").replace("{mask}", String(m + 1)).replace("{n}", String(corner + 1))} aria-valuetext={`${Math.round(p[0]) / 10}%, ${Math.round(p[1]) / 10}%`} {...drag({ kind: "mask", mask: m, corner })} />
          )),
        )}
      </svg>
      <div className="projection-canvas-actions">
        <button type="button" onClick={() => onChange(withoutMesh(projection))} disabled={!projection?.mesh}>
          {t("projection.resetMesh")}
        </button>
        <button type="button" onClick={() => onChange(withNewMask(projection))} disabled={masks.length >= MAX_MASKS}>
          {t("projection.addMask")}
        </button>
      </div>
      {masks.map((shape, m) => (
        <div className="projection-mask-row" key={m}>
          <span>{t("projection.mask").replace("{n}", String(m + 1))}</span>
          <button type="button" onClick={() => onChange(withMaskCorner(projection, m))} disabled={shape.length >= MAX_MASK_POINTS}>
            {t("projection.addCorner")}
          </button>
          <button type="button" onClick={() => onChange(withoutMask(projection, m))}>
            {t("action.delete")}
          </button>
          <span className="hint">{t("projection.minCorners").replace("{n}", String(MIN_MASK_POINTS))}</span>
        </div>
      ))}
    </div>
  );
}
