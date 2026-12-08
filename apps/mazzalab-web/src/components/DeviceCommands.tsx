import { useEffect, useState } from "react";
import type { ShowConnection } from "../api/connection";
import type { DeviceDescription } from "../api/types";
import { renderCommand } from "../devices";
import { useI18n } from "../i18n";
import { Field } from "./fields";

/** The device descriptions the server knows, fetched once for the page. */
export function useDevices(connection: ShowConnection): DeviceDescription[] {
  return useDeviceList(connection).devices;
}

/** The same, with a way to read the list again after adding one. */
export function useDeviceList(connection: ShowConnection): { devices: DeviceDescription[]; reload: () => void } {
  const [devices, setDevices] = useState<DeviceDescription[]>([]);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let current = true;
    connection
      .devices()
      .then((found) => current && setDevices(found))
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [connection, round]);
  return { devices, reload: () => setRound((value) => value + 1) };
}

/** A menu of what a patch's device takes: picking one adds its message to the cue. */
export function DeviceCommands({ connection, device, onPick }: { connection: ShowConnection; device: string | undefined; onPick: (message: string) => void }) {
  const { t } = useI18n();
  const description = useDevices(connection).find((candidate) => candidate.id === device);
  if (!description) return null;
  return (
    <Field label={t("inspector.deviceCommand")}>
      <select
        value=""
        title={description.description}
        onChange={(event) => {
          const command = description.commands[Number(event.target.value)];
          if (command) onPick(renderCommand(command));
        }}
      >
        <option value="">{`${description.name}…`}</option>
        {description.commands.map((command, index) => (
          <option key={command.name} value={index} title={command.description}>
            {command.name}
          </option>
        ))}
      </select>
    </Field>
  );
}
