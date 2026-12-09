import { useState } from "react";
import type { DeviceCommand, DeviceDescription, DeviceParameter } from "../api/types";
import { DEFAULT_PORTS, DEVICE_PROTOCOLS, blankDescription, descriptionJson, idFrom, problemsOf, withMessage, type Problem } from "../deviceDescription";
import { useI18n } from "../i18n";
import { NumberField, SelectField, TextField } from "./fields";
import { Icon } from "./icons";

const TYPES = ["string", "integer", "number"] as const;

/** A form that writes a device description: what a Network cue can send to a device, saved beside the show. */
export function DeviceEditor({ onSave, onClose }: { onSave: (json: string) => Promise<void>; onClose: () => void }) {
  const { t } = useI18n();
  const [description, setDescription] = useState<DeviceDescription>(blankDescription);
  const [idTouched, setIdTouched] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const problems = problemsOf(description);
  const hasPort = !["http_get", "http_post", "websocket"].includes(description.protocol);

  const change = (patch: Partial<DeviceDescription>) => setDescription((current) => ({ ...current, ...patch }));
  const changeCommand = (index: number, next: DeviceCommand) => change({ commands: description.commands.map((command, position) => (position === index ? next : command)) });
  const changeParameter = (command: number, index: number, patch: Partial<DeviceParameter>) =>
    changeCommand(command, {
      ...description.commands[command],
      parameters: (description.commands[command].parameters ?? []).map((parameter, position) => (position === index ? { ...parameter, ...patch } : parameter)),
    });
  const say = (problem: Problem) => {
    const command = "command" in problem ? description.commands[problem.command]?.name || `#${problem.command + 1}` : "";
    return t(`deviceEditor.problem.${problem.code}`).replace("{command}", command).replace("{name}", "name" in problem ? problem.name : "");
  };
  const save = () => {
    setSaving(true);
    onSave(descriptionJson(description))
      .then(onClose)
      .catch((failure: Error) => {
        setError(failure.message);
        setSaving(false);
      });
  };
  const numberOrUndefined = (text: string) => (text.trim() === "" || !Number.isFinite(Number(text)) ? undefined : Number(text));

  return (
    <fieldset className="device-editor">
      <legend>{t("deviceEditor.title")}</legend>
      <p className="hint">{t("deviceEditor.hint")}</p>
      <div className="row">
        <TextField
          label={t("deviceEditor.name")}
          value={description.name}
          onCommit={(name) => change({ name, ...(idTouched ? {} : { id: idFrom(name) }) })}
        />
        <TextField label={t("deviceEditor.id")} value={description.id} onCommit={(id) => { setIdTouched(true); change({ id }); }} />
        <TextField label={t("deviceEditor.manufacturer")} value={description.manufacturer ?? ""} onCommit={(manufacturer) => change({ manufacturer })} />
        <TextField label={t("deviceEditor.category")} value={description.category ?? ""} onCommit={(category) => change({ category })} />
      </div>
      <div className="row">
        <SelectField
          label={t("settings.protocol")}
          value={description.protocol}
          options={DEVICE_PROTOCOLS.map((protocol) => ({ value: protocol, label: t(`protocol.${protocol}`) }))}
          onChange={(protocol) => change({ protocol, port: DEFAULT_PORTS[protocol] ?? undefined })}
        />
        {hasPort && <NumberField label={t("settings.port")} value={description.port ?? 8000} min={1} onCommit={(port) => change({ port: Math.min(65535, Math.round(port)) })} />}
        <TextField label={t("deviceEditor.about")} value={description.description ?? ""} onCommit={(text) => change({ description: text })} />
      </div>

      <h4>{t("deviceEditor.commands")}</h4>
      {description.commands.map((command, index) => (
        <div className="device-command" key={index}>
          <div className="row">
            <TextField label={t("deviceEditor.commandName")} value={command.name} onCommit={(name) => changeCommand(index, { ...command, name })} />
            <TextField label={t("deviceEditor.message")} value={command.message} code onCommit={(message) => changeCommand(index, withMessage(command, message))} />
            <button
              className="icon-button quiet"
              title={t("action.delete")}
              disabled={description.commands.length === 1}
              onClick={() => change({ commands: description.commands.filter((_, position) => position !== index) })}
            >
              <Icon name="trash" size={14} />
            </button>
          </div>
          {(command.parameters ?? []).map((parameter, at) => (
            <div className="row device-parameter" key={parameter.name}>
              <span className="parameter-name">{`{${parameter.name}}`}</span>
              <SelectField
                label={t("deviceEditor.type")}
                value={parameter.type ?? "string"}
                options={TYPES.map((type) => ({ value: type, label: t(`deviceEditor.type.${type}`) }))}
                onChange={(type) => changeParameter(index, at, { type, default: type === "string" ? String(parameter.default) : Number(parameter.default) || 0 })}
              />
              <TextField
                label={t("deviceEditor.default")}
                value={String(parameter.default)}
                onCommit={(text) => changeParameter(index, at, { default: (parameter.type ?? "string") === "string" ? text : (numberOrUndefined(text) ?? text) })}
              />
              {(parameter.type ?? "string") !== "string" && (
                <>
                  <TextField label={t("deviceEditor.min")} value={parameter.min === undefined ? "" : String(parameter.min)} onCommit={(text) => changeParameter(index, at, { min: numberOrUndefined(text) })} />
                  <TextField label={t("deviceEditor.max")} value={parameter.max === undefined ? "" : String(parameter.max)} onCommit={(text) => changeParameter(index, at, { max: numberOrUndefined(text) })} />
                </>
              )}
            </div>
          ))}
        </div>
      ))}
      <div className="row">
        <button onClick={() => change({ commands: [...description.commands, { name: "", message: "" }] })}>
          <Icon name="plus" size={12} />
          {t("deviceEditor.addCommand")}
        </button>
      </div>

      {problems.length > 0 && (
        <ul className="hint warn" aria-live="polite">
          {problems.map((problem, index) => (
            <li key={index}>{say(problem)}</li>
          ))}
        </ul>
      )}
      {error && (
        <p className="hint error" role="alert">
          {error}
        </p>
      )}
      <div className="row">
        <button className="primary" disabled={problems.length > 0 || saving} onClick={save}>
          {t("deviceEditor.save")}
        </button>
        <button onClick={onClose}>{t("action.cancel")}</button>
      </div>
    </fieldset>
  );
}
