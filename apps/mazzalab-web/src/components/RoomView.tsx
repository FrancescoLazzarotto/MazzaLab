import { useRef, useState } from "react";
import type { Placement, Room } from "../api/types";
import { useI18n } from "../i18n";
import { extentOf, fromPicture, toPicture } from "../room";

type Drag = { kind: "speaker"; index: number; x: number; y: number } | { kind: "sound"; x: number; y: number } | { kind: "path"; index: number; x: number; y: number };

/**
 * The room seen from above, the stage at the top and the listener's seat in
 * the middle. Speakers can be dragged where they stand, and so can the sound
 * put in the room; both move on release.
 */
export function RoomView({
  room,
  placement,
  channels = 1,
  onMoveSpeaker,
  onPlace,
  path,
  onMovePathPoint,
}: {
  room: Room | undefined;
  placement?: Placement;
  /** How many channels the sound has: those of a wide file are drawn apart. */
  channels?: number;
  onMoveSpeaker?: (index: number, x: number, y: number) => void;
  onPlace?: (x: number, y: number) => void;
  /** A route the sound takes through the room: drawn as a line with numbered points. */
  path?: Placement[];
  onMovePathPoint?: (index: number, x: number, y: number) => void;
}) {
  const { t } = useI18n();
  const box = useRef<SVGSVGElement>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const extent = extentOf(room, placement, path);
  const unit = extent.x / 20;
  const point = (event: React.PointerEvent) => {
    const rect = box.current?.getBoundingClientRect();
    if (!rect || rect.width === 0 || rect.height === 0) return null;
    return fromPicture(extent, (event.clientX - rect.left) / rect.width, (event.clientY - rect.top) / rect.height);
  };
  const sound = drag?.kind === "sound" ? drag : placement;
  const metresX = Array.from({ length: Math.floor(extent.x / 100) * 2 + 1 }, (_, index) => (index - Math.floor(extent.x / 100)) * 100);
  const metresY = Array.from({ length: Math.floor(extent.y / 100) * 2 + 1 }, (_, index) => (index - Math.floor(extent.y / 100)) * 100);
  return (
    <svg
      ref={box}
      className="room-view"
      viewBox={`0 0 ${extent.x * 2} ${extent.y * 2}`}
      role="img"
      aria-label={t("room.title")}
      onPointerMove={(event) => {
        if (!drag) return;
        const next = point(event);
        if (next) setDrag({ ...drag, ...next });
      }}
      onPointerUp={() => {
        if (drag?.kind === "speaker") onMoveSpeaker?.(drag.index, drag.x, drag.y);
        if (drag?.kind === "sound") onPlace?.(drag.x, drag.y);
        if (drag?.kind === "path") onMovePathPoint?.(drag.index, drag.x, drag.y);
        setDrag(null);
      }}
    >
      {metresX.map((x) => (
        <line key={`x${x}`} className={x === 0 ? "room-axis" : "room-grid"} x1={toPicture(extent, x, 0).x} x2={toPicture(extent, x, 0).x} y1={0} y2={extent.y * 2} />
      ))}
      {metresY.map((y) => (
        <line key={`y${y}`} className={y === 0 ? "room-axis" : "room-grid"} y1={toPicture(extent, 0, y).y} y2={toPicture(extent, 0, y).y} x1={0} x2={extent.x * 2} />
      ))}
      <text className="room-label" x={extent.x} y={unit * 1.4} textAnchor="middle" fontSize={unit * 0.9}>
        {t("room.stage")}
      </text>
      <g transform={`translate(${toPicture(extent, 0, 0).x} ${toPicture(extent, 0, 0).y})`}>
        <title>{t("room.seat")}</title>
        <circle className="room-seat" r={unit * 0.55} />
        <circle className="room-seat-dot" r={unit * 0.2} />
      </g>
      {(room?.speakers ?? []).map((speaker, index) => {
        const at = drag?.kind === "speaker" && drag.index === index ? drag : speaker;
        const place = toPicture(extent, at.x, at.y);
        return (
          <g
            key={index}
            className={onMoveSpeaker ? "room-speaker movable" : "room-speaker"}
            transform={`translate(${place.x} ${place.y})`}
            onPointerDown={(event) => {
              if (!onMoveSpeaker) return;
              event.stopPropagation();
              box.current?.setPointerCapture(event.pointerId);
              setDrag({ kind: "speaker", index, x: speaker.x, y: speaker.y });
            }}
          >
            <title>{`${speaker.name} · ${t("room.channel")} ${speaker.channel + 1}`}</title>
            <rect x={-unit * 0.7} y={-unit * 0.7} width={unit * 1.4} height={unit * 1.4} rx={unit * 0.25} />
            <text y={unit * 0.3} textAnchor="middle" fontSize={unit * 0.9}>
              {speaker.channel + 1}
            </text>
          </g>
        );
      })}
      {path && path.length > 1 && (
        <polyline
          className="room-path"
          points={path
            .map((point, index) => {
              const at = drag?.kind === "path" && drag.index === index ? drag : point;
              const place = toPicture(extent, at.x, at.y);
              return `${place.x},${place.y}`;
            })
            .join(" ")}
        />
      )}
      {path?.map((point, index) => {
        const at = drag?.kind === "path" && drag.index === index ? drag : point;
        const place = toPicture(extent, at.x, at.y);
        return (
          <g
            key={`path${index}`}
            className={onMovePathPoint ? "room-path-point movable" : "room-path-point"}
            transform={`translate(${place.x} ${place.y})`}
            onPointerDown={(event) => {
              if (!onMovePathPoint) return;
              event.stopPropagation();
              box.current?.setPointerCapture(event.pointerId);
              setDrag({ kind: "path", index, x: point.x, y: point.y });
            }}
          >
            <title>{`${t("room.pathPoint")} ${index + 1}`}</title>
            <circle r={unit * 0.6} />
            <text y={unit * 0.3} textAnchor="middle" fontSize={unit * 0.8}>
              {index + 1}
            </text>
          </g>
        );
      })}
      {sound && onPlace !== undefined && (
        <g
          className="room-sound movable"
          onPointerDown={(event) => {
            event.stopPropagation();
            box.current?.setPointerCapture(event.pointerId);
            setDrag({ kind: "sound", x: sound.x, y: sound.y });
          }}
        >
          <title>{t("room.sound")}</title>
          {Array.from({ length: Math.min(channels, 8) }, (_, channel) => {
            const width = placement?.width ?? 0;
            const offset = (channel - (Math.min(channels, 8) - 1) / 2) * width;
            const place = toPicture(extent, sound.x + offset, sound.y);
            return <circle key={channel} className="room-sound-dot" cx={place.x} cy={place.y} r={unit * (channels > 1 && width > 0 ? 0.55 : 0.8)} />;
          })}
        </g>
      )}
      {sound && onPlace === undefined && (
        <circle className="room-sound-dot" cx={toPicture(extent, sound.x, sound.y).x} cy={toPicture(extent, sound.x, sound.y).y} r={unit * 0.8} />
      )}
    </svg>
  );
}
