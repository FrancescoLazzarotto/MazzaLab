import { useRef, useState } from "react";
import type { ShowConnection } from "../api/connection";
import type { Cue, MidiPatch } from "../api/types";
import { useI18n } from "../i18n";
import { NumberField, TextField } from "./fields";
import { PatchField } from "./MidiFields";

type MidiFileCue = Extract<Cue, { type: "midi_file" }>;

/** A MIDI File cue: the file, the patch it plays to and how fast. Its length is read by the server. */
export function MidiFileFields({ connection, cue, patches, set }: { connection: ShowConnection; cue: MidiFileCue; patches: MidiPatch[]; set: (patch: Partial<MidiFileCue>) => void }) {
  const { t } = useI18n();
  const picker = useRef<HTMLInputElement>(null);
  const [progress, setProgress] = useState<number | null>(null);
  // A new file has a length of its own, to be read again.
  const setFile = (file: string | undefined) => set({ file, media_duration: undefined });
  return (
    <div className="form-columns">
      <div className="form-column grow">
        <div className="file-field">
          <TextField label={t("inspector.file")} value={cue.file ?? ""} placeholder="media/song.mid" onCommit={(next) => setFile(next || undefined)} />
          <button onClick={() => picker.current?.click()} disabled={progress !== null}>
            {progress === null ? t("inspector.chooseFile") : `${Math.round(progress * 100)}%`}
          </button>
          <input
            ref={picker}
            type="file"
            accept="audio/midi,.mid,.midi,.smf"
            hidden
            onChange={(event) => {
              const chosen = event.target.files?.[0];
              event.target.value = "";
              if (!chosen) return;
              setProgress(0);
              connection
                .uploadMedia(chosen, setProgress)
                .then(setFile)
                .catch((error: Error) => connection.toast("error", `${chosen.name}: ${error.message}`))
                .finally(() => setProgress(null));
            }}
          />
        </div>
      </div>
      <div className="form-column">
        <PatchField patch={cue.patch} patches={patches} onChange={(patch) => set({ patch })} />
        <NumberField label={t("inspector.rate")} value={cue.rate ?? 1} step={0.05} min={0.05} onCommit={(rate) => set({ rate })} />
      </div>
    </div>
  );
}
