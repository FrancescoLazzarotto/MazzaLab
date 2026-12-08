import type { OutputChannel } from "../api/types";
import { useI18n } from "../i18n";
import { useDraft } from "./fields";

/** The longest delay the server accepts, in ms. */
export const MAX_DELAY_MS = 500;

/** The channels with the settings that differ from neutral kept, and trailing neutral ones dropped. */
export function tidy(channels: OutputChannel[]): OutputChannel[] | undefined {
  const neutral = (channel: OutputChannel) => !channel.name && !channel.level_db && !channel.mute && !channel.invert && !channel.delay_ms;
  const list = [...channels];
  while (list.length > 0 && neutral(list[list.length - 1])) list.pop();
  return list.length === 0 ? undefined : list;
}

function TextCell({ value, label, onCommit, className }: { value: string; label: string; onCommit: (value: string) => void; className?: string }) {
  const [draft, setDraft, revert] = useDraft(value);
  return (
    <input
      className={className}
      aria-label={label}
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={() => (draft !== value ? onCommit(draft) : undefined)}
      onKeyDown={(event) => {
        if (event.key === "Enter") event.currentTarget.blur();
        if (event.key === "Escape") {
          event.stopPropagation();
          revert();
        }
      }}
    />
  );
}

function NumberCell({ value, label, onCommit, min, max, step }: { value: number; label: string; onCommit: (value: number) => void; min: number; max: number; step: number }) {
  const [draft, setDraft, revert] = useDraft(String(value));
  const commit = () => {
    const parsed = Number.parseFloat(draft.replace(",", "."));
    if (!Number.isFinite(parsed)) return revert();
    const clamped = Math.min(max, Math.max(min, parsed));
    if (clamped !== value) onCommit(clamped);
    else revert();
  };
  return (
    <input
      type="number"
      aria-label={label}
      min={min}
      max={max}
      step={step}
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === "Enter") event.currentTarget.blur();
        if (event.key === "Escape") {
          event.stopPropagation();
          revert();
        }
      }}
    />
  );
}

/**
 * The output channels of the device: a name, a trim in dB, mute, polarity
 * and a delay for each, applied to everything after the mix.
 */
export function ChannelStrips({ count, channels, onChange }: { count: number; channels: OutputChannel[]; onChange: (channels: OutputChannel[] | undefined) => void }) {
  const { t } = useI18n();
  const rows = Math.min(64, Math.max(count, channels.length));
  const set = (index: number, patch: Partial<OutputChannel>) => {
    const next = Array.from({ length: Math.max(channels.length, index + 1) }, (_, at) => channels[at] ?? {});
    next[index] = { ...next[index], ...patch };
    onChange(tidy(next));
  };
  return (
    <fieldset className="channel-strips">
      <legend>{t("settings.channelStrips")}</legend>
      <p className="hint">{t("settings.channelStripsHint")}</p>
      <div className="channel-grid" role="table">
        <div className="channel-head" role="row">
          <span role="columnheader">#</span>
          <span role="columnheader">{t("settings.channelName")}</span>
          <span role="columnheader">{t("settings.channelTrim")}</span>
          <span role="columnheader">{t("settings.channelMute")}</span>
          <span role="columnheader">{t("settings.channelInvert")}</span>
          <span role="columnheader">{t("settings.channelDelay")}</span>
        </div>
        {Array.from({ length: rows }, (_, index) => {
          const channel = channels[index] ?? {};
          const number = index + 1;
          return (
            <div className="channel-row" role="row" key={index}>
              <span className="channel-number">{number}</span>
              <TextCell value={channel.name ?? ""} label={`${t("settings.channelName")} ${number}`} onCommit={(name) => set(index, { name: name.trim() || undefined })} />
              <NumberCell value={channel.level_db ?? 0} label={`${t("settings.channelTrim")} ${number}`} min={-60} max={12} step={0.5} onCommit={(level_db) => set(index, { level_db: level_db || undefined })} />
              <input type="checkbox" aria-label={`${t("settings.channelMute")} ${number}`} checked={channel.mute ?? false} onChange={(event) => set(index, { mute: event.target.checked || undefined })} />
              <input type="checkbox" aria-label={`${t("settings.channelInvert")} ${number}`} checked={channel.invert ?? false} onChange={(event) => set(index, { invert: event.target.checked || undefined })} />
              <NumberCell value={channel.delay_ms ?? 0} label={`${t("settings.channelDelay")} ${number}`} min={0} max={MAX_DELAY_MS} step={0.1} onCommit={(delay_ms) => set(index, { delay_ms: delay_ms || undefined })} />
            </div>
          );
        })}
      </div>
    </fieldset>
  );
}
