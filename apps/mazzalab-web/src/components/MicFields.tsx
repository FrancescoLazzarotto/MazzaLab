import { useEffect, useState } from "react";
import type { ShowConnection } from "../api/connection";
import type { Cue, InputDevice } from "../api/types";
import { useI18n } from "../i18n";
import { asAudioCue, formatChannels, missingChannels, parseChannels, startingMicMatrix, takenChannels } from "../micCue";
import { CheckField, LevelField, SelectField, TextField, TimeField } from "./fields";
import { EffectsEditor } from "./EffectsEditor";
import { MatrixEditor } from "./MatrixEditor";

type Mic = Extract<Cue, { type: "mic" }>;
type Patch = Record<string, unknown>;

/** A live input through the show's outputs: which input and channels, at what level, and where each goes. */
export function MicFields({ connection, cue, outputs, set }: { connection: ShowConnection; cue: Mic; outputs: number; set: (patch: Patch) => void }) {
  const { t } = useI18n();
  const [inputs, setInputs] = useState<InputDevice[] | null>(null);
  useEffect(() => {
    let current = true;
    connection
      .audioInfo()
      .then((info) => current && setInputs(info.inputs ?? []))
      .catch(() => current && setInputs([]));
    return () => {
      current = false;
    };
  }, [connection]);

  const known = inputs?.find((device) => device.id === cue.device);
  const missing = missingChannels(takenChannels(cue), known);
  return (
    <div className="form-columns">
      <div className="form-column">
        <SelectField
          label={t("mic.input")}
          value={cue.device ?? ""}
          options={[
            { value: "", label: t("mic.defaultInput") },
            ...(inputs ?? []).map((device) => ({ value: device.id, label: `${device.name} (${device.max_channels} ch)` })),
            // An input the show was set up with stays visible when it is not there.
            ...(cue.device && inputs !== null && !known ? [{ value: cue.device, label: `${cue.device} (${t("settings.unplugged")})` }] : []),
          ]}
          onChange={(device) => set({ device: device || undefined })}
        />
        <TextField
          label={t("mic.channels")}
          value={formatChannels(cue.channels ?? [])}
          placeholder="1"
          onCommit={(text) => set({ channels: parseChannels(text), matrix: undefined })}
        />
        {missing.length > 0 && <p className="hint warn">{t("mic.noSuchChannel")}</p>}
        <LevelField label={t("inspector.level")} value={cue.level_db ?? 0} onCommit={(level_db) => set({ level_db })} />
        <TimeField label={t("mic.fadeIn")} value={cue.fade_in ?? 0} onCommit={(fade_in) => set({ fade_in: fade_in || undefined })} />
      </div>
      <div className="form-column grow">
        <CheckField
          label={t("mic.matrix")}
          checked={cue.matrix !== undefined}
          onChange={(on) => set({ matrix: on ? startingMicMatrix(takenChannels(cue).length, Math.max(2, outputs)) : undefined })}
        />
        {cue.matrix !== undefined && <MatrixEditor cue={asAudioCue(cue)} outputs={outputs} onChange={(matrix) => set({ matrix })} />}
        <details className="cue-effects">
          <summary>{t("effects.title")}</summary>
          <EffectsEditor effects={cue.sound_effects ?? []} onChange={(sound_effects) => set({ sound_effects })} />
        </details>
      </div>
    </div>
  );
}
