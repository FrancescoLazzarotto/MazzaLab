import type { Panner, Placement, Room } from "../api/types";
import { useI18n } from "../i18n";
import { MAX_PATH_POINTS, addPathPoint, addSpeaker, centimetres, changePathPoint, changeSpeaker, hasSpeakers, metres, removePathPoint, removeSpeaker, startingPath } from "../room";
import { CheckField, NumberField, SelectField, TextField, useDraft } from "./fields";
import { Icon } from "./icons";
import { RoomView } from "./RoomView";

/** A box in a table row: edited as text, kept on Enter or leaving it, put back on Escape. */
function Cell({ label, value, onCommit, narrow = false }: { label: string; value: string; onCommit: (text: string) => void; narrow?: boolean }) {
  const [draft, setDraft, revert] = useDraft(value);
  const commit = () => {
    if (draft !== value) onCommit(draft);
  };
  return (
    <input
      className={narrow ? "cell narrow" : "cell"}
      aria-label={label}
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={() => {
        commit();
      }}
      onKeyDown={(event) => {
        if (event.key === "Enter") commit();
        if (event.key === "Escape") revert();
      }}
    />
  );
}

/** The room of speakers: where each stands and which output channel it is wired to, and how sounds are panned between them. */
export function RoomEditor({ room, onChange }: { room: Room | undefined; onChange: (room: Room | undefined) => void }) {
  const { t } = useI18n();
  const speakers = room?.speakers ?? [];
  const panner: Panner = room?.panner ?? "dbap";
  const set = (next: Room) => onChange(next.speakers.length === 0 && next.panner === undefined ? undefined : next);
  return (
    <fieldset className="room-editor">
      <legend>{t("room.title")}</legend>
      <RoomView room={room} onMoveSpeaker={(index, x, y) => room && set(changeSpeaker(room, index, { x, y }))} />
      {speakers.length > 0 && (
        <div className="room-table" role="table" aria-label={t("room.speakers")}>
          <div className="room-row head" role="row">
            <span>{t("room.name")}</span>
            <span>{t("room.x")}</span>
            <span>{t("room.y")}</span>
            <span>{t("room.channel")}</span>
            <span />
          </div>
          {speakers.map((speaker, index) => (
            <div className="room-row" role="row" key={index}>
              <Cell label={t("room.name")} value={speaker.name} onCommit={(name) => room && set(changeSpeaker(room, index, { name: name.trim() || speaker.name }))} />
              <Cell narrow label={t("room.x")} value={metres(speaker.x)} onCommit={(text) => { const x = centimetres(text); if (room && x !== undefined) set(changeSpeaker(room, index, { x })); }} />
              <Cell narrow label={t("room.y")} value={metres(speaker.y)} onCommit={(text) => { const y = centimetres(text); if (room && y !== undefined) set(changeSpeaker(room, index, { y })); }} />
              <Cell
                narrow
                label={t("room.channel")}
                value={String(speaker.channel + 1)}
                onCommit={(text) => {
                  const channel = Number.parseInt(text, 10) - 1;
                  if (room && Number.isInteger(channel) && channel >= 0 && channel < 64) set(changeSpeaker(room, index, { channel }));
                }}
              />
              <button className="icon-button quiet" title={t("action.delete")} onClick={() => room && set(removeSpeaker(room, index))}>
                <Icon name="trash" size={14} />
              </button>
            </div>
          ))}
        </div>
      )}
      <div className="row">
        <button onClick={() => set(addSpeaker(room))} disabled={speakers.length >= 64}>
          <Icon name="plus" size={12} />
          {t("room.add")}
        </button>
        {speakers.length > 0 && (
          <SelectField
            label={t("room.panner")}
            value={panner}
            options={[
              { value: "dbap", label: t("room.dbap") },
              { value: "vbap", label: t("room.vbap") },
            ]}
            onChange={(next) => room && set({ ...room, panner: next === "dbap" ? undefined : next })}
          />
        )}
        {speakers.length > 0 && panner === "dbap" && (
          <>
            <NumberField label={t("room.rolloff")} value={room?.rolloff_db ?? 6} min={0} step={1} onCommit={(rolloff) => room && set({ ...room, rolloff_db: Math.min(24, Math.round(rolloff)) === 6 ? undefined : Math.min(24, Math.round(rolloff)) })} />
            <NumberField label={t("room.blur")} value={room?.blur_cm ?? 50} min={1} step={10} onCommit={(blur) => room && set({ ...room, blur_cm: Math.min(2000, Math.round(blur)) === 50 ? undefined : Math.min(2000, Math.round(blur)) })} />
          </>
        )}
      </div>
      <p className="hint">{t("room.hint")}</p>
    </fieldset>
  );
}

/**
 * Putting a sound in the room: a switch, the room with the sound in it to drag
 * about, and how far apart the channels of a wide file stand.
 */
export function PlacementFields({
  room,
  placement,
  channels,
  label,
  onChange,
}: {
  room: Room | undefined;
  placement: Placement | undefined;
  channels: number;
  label: string;
  onChange: (placement: Placement | undefined) => void;
}) {
  const { t } = useI18n();
  if (!hasSpeakers(room)) return placement === undefined ? null : <p className="hint warn">{t("room.noRoom")}</p>;
  return (
    <div className="placement">
      <CheckField label={label} checked={placement !== undefined} onChange={(on) => onChange(on ? { x: 0, y: 300, width: channels > 1 ? 200 : undefined } : undefined)} />
      {placement !== undefined && (
        <>
          <RoomView room={room} placement={placement} channels={channels} onPlace={(x, y) => onChange({ ...placement, x, y })} />
          <div className="row">
            <TextField label={t("room.x")} value={metres(placement.x)} onCommit={(text) => { const x = centimetres(text); if (x !== undefined) onChange({ ...placement, x }); }} />
            <TextField label={t("room.y")} value={metres(placement.y)} onCommit={(text) => { const y = centimetres(text); if (y !== undefined) onChange({ ...placement, y }); }} />
            {channels > 1 && (
              <TextField
                label={t("room.width")}
                value={metres(placement.width ?? 0)}
                onCommit={(text) => {
                  const width = centimetres(text);
                  if (width !== undefined && width >= 0) onChange({ ...placement, width: width === 0 ? undefined : width });
                }}
              />
            )}
          </div>
        </>
      )}
    </div>
  );
}

/** A route through the room that a Fade cue walks the sound along, over its whole duration. */
export function PathFields({ room, path, onChange }: { room: Room | undefined; path: Placement[] | undefined; onChange: (path: Placement[] | undefined) => void }) {
  const { t } = useI18n();
  if (!hasSpeakers(room)) return null;
  const points = path ?? [];
  return (
    <div className="placement">
      <CheckField label={t("room.path")} checked={points.length > 0} onChange={(on) => onChange(on ? startingPath() : undefined)} />
      {points.length > 0 && (
        <>
          <RoomView room={room} path={points} onMovePathPoint={(index, x, y) => onChange(changePathPoint(points, index, { x, y }))} />
          {points.map((point, index) => (
            <div className="row" key={index}>
              <span className="path-number">{index + 1}</span>
              <TextField label={t("room.x")} value={metres(point.x)} onCommit={(text) => { const x = centimetres(text); if (x !== undefined) onChange(changePathPoint(points, index, { x })); }} />
              <TextField label={t("room.y")} value={metres(point.y)} onCommit={(text) => { const y = centimetres(text); if (y !== undefined) onChange(changePathPoint(points, index, { y })); }} />
              <button className="icon-button quiet" title={t("action.delete")} disabled={points.length <= 2} onClick={() => onChange(removePathPoint(points, index))}>
                <Icon name="trash" size={13} />
              </button>
            </div>
          ))}
          <button type="button" onClick={() => onChange(addPathPoint(points))} disabled={points.length >= MAX_PATH_POINTS}>
            <Icon name="plus" size={12} />
            {t("room.addPathPoint")}
          </button>
          <p className="hint">{t("room.pathHint")}</p>
        </>
      )}
    </div>
  );
}
