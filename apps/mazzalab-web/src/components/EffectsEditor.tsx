import type { EqBand, EqShape, OutputEffect } from "../api/types";
import { EFFECT_TYPES, MAX_EQ_BANDS, moved, newBand, newEffect, patched, without } from "../effects";
import { useI18n } from "../i18n";
import { CheckField, NumberField, SelectField } from "./fields";
import { Icon } from "./icons";

const SHAPES: EqShape[] = ["peak", "low_shelf", "high_shelf", "high_pass", "low_pass"];
const SHAPE_LABELS = {
  peak: "effects.shape.peak",
  low_shelf: "effects.shape.low_shelf",
  high_shelf: "effects.shape.high_shelf",
  high_pass: "effects.shape.high_pass",
  low_pass: "effects.shape.low_pass",
} as const;
const TYPE_LABELS = {
  eq: "effects.type.eq",
  compressor: "effects.type.compressor",
  limiter: "effects.type.limiter",
  delay: "effects.type.delay",
} as const;

/** Whether this shape does something with a gain (the filters only cut). */
const hasGain = (shape: EqShape | undefined) => shape === undefined || shape === "peak" || shape === "low_shelf" || shape === "high_shelf";

function BandRow({ band, onChange, onRemove }: { band: EqBand; onChange: (patch: Partial<EqBand>) => void; onRemove: () => void }) {
  const { t } = useI18n();
  return (
    <div className="row wrap effect-band">
      <SelectField label={t("effects.shape")} value={band.shape ?? "peak"} options={SHAPES.map((shape) => ({ value: shape, label: t(SHAPE_LABELS[shape]) }))} onChange={(shape) => onChange({ shape })} />
      <NumberField label={t("effects.frequency")} value={band.frequency ?? 1000} min={10} step={10} onCommit={(frequency) => onChange({ frequency: Math.min(20000, frequency) })} />
      {hasGain(band.shape) && <NumberField label={t("effects.gain")} value={band.gain_db ?? 0} step={0.5} onCommit={(gain_db) => onChange({ gain_db: Math.max(-24, Math.min(24, gain_db)) })} />}
      <NumberField label="Q" value={band.q ?? 1} min={0.1} step={0.1} onCommit={(q) => onChange({ q: Math.min(20, q) })} />
      <button className="icon-button quiet" onClick={onRemove} title={t("effects.removeBand")} aria-label={t("effects.removeBand")}>
        <Icon name="close" size={13} />
      </button>
    </div>
  );
}

function Parameters({ effect, onChange }: { effect: OutputEffect; onChange: (patch: Partial<OutputEffect>) => void }) {
  const { t } = useI18n();
  // The patch is checked against the effect's own type where it is made.
  const set = (patch: object) => onChange(patch as Partial<OutputEffect>);
  switch (effect.type) {
    case "eq": {
      const bands = effect.bands ?? [];
      return (
        <>
          {bands.map((band, index) => (
            <BandRow key={index} band={band} onChange={(patch) => set({ bands: patched(bands, index, patch) })} onRemove={() => set({ bands: without(bands, index) })} />
          ))}
          {bands.length < MAX_EQ_BANDS && (
            <button className="add-band" onClick={() => set({ bands: [...bands, newBand(bands)] })}>
              <Icon name="plus" size={12} /> {t("effects.addBand")}
            </button>
          )}
        </>
      );
    }
    case "compressor":
      return (
        <div className="row wrap">
          <NumberField label={t("effects.threshold")} value={effect.threshold_db ?? -18} step={1} onCommit={(threshold_db) => set({ threshold_db: Math.max(-80, Math.min(0, threshold_db)) })} />
          <NumberField label={t("effects.ratio")} value={effect.ratio ?? 3} min={1} step={0.5} onCommit={(ratio) => set({ ratio: Math.min(100, ratio) })} />
          <NumberField label={t("effects.attack")} value={effect.attack_ms ?? 10} min={0.1} step={1} onCommit={(attack_ms) => set({ attack_ms })} />
          <NumberField label={t("effects.release")} value={effect.release_ms ?? 120} min={1} step={10} onCommit={(release_ms) => set({ release_ms })} />
          <NumberField label={t("effects.makeup")} value={effect.makeup_db ?? 0} step={0.5} onCommit={(makeup_db) => set({ makeup_db: Math.max(-24, Math.min(24, makeup_db)) })} />
        </div>
      );
    case "limiter":
      return (
        <div className="row wrap">
          <NumberField label={t("effects.ceiling")} value={effect.ceiling_db ?? -1} step={0.5} onCommit={(ceiling_db) => set({ ceiling_db: Math.max(-24, Math.min(0, ceiling_db)) })} />
          <NumberField label={t("effects.release")} value={effect.release_ms ?? 80} min={1} step={10} onCommit={(release_ms) => set({ release_ms })} />
        </div>
      );
    case "delay":
      return (
        <div className="row wrap">
          <NumberField label={t("effects.time")} value={effect.time_ms ?? 250} min={1} step={10} onCommit={(time_ms) => set({ time_ms: Math.min(2000, time_ms) })} />
          <NumberField label={t("effects.feedback")} value={effect.feedback ?? 0} min={0} step={0.05} onCommit={(feedback) => set({ feedback: Math.min(0.95, feedback) })} />
          <NumberField label={t("effects.mix")} value={effect.mix ?? 0.3} min={0} step={0.05} onCommit={(mix) => set({ mix: Math.min(1, mix) })} />
        </div>
      );
  }
}

/**
 * The effects on the mix of the outputs, in the order they run: an equalizer,
 * a compressor, a limiter, an echo. Changing one starts the chain over, so
 * an echo's tail is cut short.
 */
export function EffectsEditor({ effects, onChange }: { effects: OutputEffect[]; onChange: (effects: OutputEffect[] | undefined) => void }) {
  const { t } = useI18n();
  const commit = (next: OutputEffect[]) => onChange(next.length === 0 ? undefined : next);
  return (
    <fieldset className="channel-strips effects">
      <legend>{t("effects.title")}</legend>
      <p className="hint">{t("effects.hint")}</p>
      {effects.map((effect, index) => (
        <div className={effect.bypass ? "effect bypassed" : "effect"} key={index}>
          <header>
            <strong>{t(TYPE_LABELS[effect.type])}</strong>
            <CheckField label={t("effects.bypass")} checked={effect.bypass ?? false} onChange={(bypass) => commit(patched(effects, index, { bypass }))} />
            <button className="icon-button quiet" disabled={index === 0} onClick={() => commit(moved(effects, index, -1))} title={t("effects.earlier")} aria-label={t("effects.earlier")}>
              <Icon name="up" size={13} />
            </button>
            <button className="icon-button quiet down" disabled={index === effects.length - 1} onClick={() => commit(moved(effects, index, 1))} title={t("effects.later")} aria-label={t("effects.later")}>
              <Icon name="up" size={13} />
            </button>
            <button className="icon-button quiet" onClick={() => commit(without(effects, index))} title={t("effects.remove")} aria-label={t("effects.remove")}>
              <Icon name="trash" size={13} />
            </button>
          </header>
          <Parameters effect={effect} onChange={(patch) => commit(patched(effects, index, patch))} />
        </div>
      ))}
      <div className="effect-add">
        {EFFECT_TYPES.map((type) => (
          <button key={type} onClick={() => commit([...effects, newEffect(type)])}>
            <Icon name="plus" size={12} /> {t(TYPE_LABELS[type])}
          </button>
        ))}
      </div>
    </fieldset>
  );
}
