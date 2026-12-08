import type { PictureEffect, PictureEffectKind } from "../api/types";
import { useI18n } from "../i18n";
import { PICTURE_EFFECTS, addEffect, changeEffect, clampAmount, effectInfo } from "../pictureEffects";
import { Icon } from "./icons";
import { NumberField } from "./fields";

/** The colour adjustments and the blur on a picture, one after the other. */
export function PictureEffectsFields({ effects, onChange }: { effects: PictureEffect[] | undefined; onChange: (effects: PictureEffect[] | undefined) => void }) {
  const { t } = useI18n();
  const list = effects ?? [];
  return (
    <fieldset className="picture-effects">
      <legend>{t("pictureEffects.title")}</legend>
      {list.map((effect, index) => {
        const info = effectInfo(effect.kind);
        return (
          <div className="row picture-effect" key={index}>
            <select
              aria-label={t("pictureEffects.kind")}
              value={effect.kind}
              onChange={(event) => {
                const kind = event.target.value as PictureEffectKind;
                onChange(changeEffect(list, index, { kind, amount: clampAmount(kind, effect.amount) }));
              }}
            >
              {PICTURE_EFFECTS.map((option) => (
                <option key={option.kind} value={option.kind}>
                  {t(`pictureEffects.${option.kind}`)}
                </option>
              ))}
            </select>
            <NumberField
              label={`${t("pictureEffects.amount")} (${info.unit})`}
              value={effect.amount}
              step={info.step}
              onCommit={(amount) => onChange(changeEffect(list, index, { amount: clampAmount(effect.kind, amount) }))}
            />
            <button className="icon-button quiet" title={t("action.delete")} onClick={() => onChange(changeEffect(list, index, undefined))}>
              <Icon name="trash" size={14} />
            </button>
          </div>
        );
      })}
      <div className="row">
        <select
          aria-label={t("pictureEffects.add")}
          value=""
          onChange={(event) => {
            if (event.target.value) onChange(addEffect(effects, event.target.value as PictureEffectKind));
          }}
        >
          <option value="">{t("pictureEffects.add")}</option>
          {PICTURE_EFFECTS.map((option) => (
            <option key={option.kind} value={option.kind}>
              {t(`pictureEffects.${option.kind}`)}
            </option>
          ))}
        </select>
      </div>
      {list.some((effect) => effect.kind === "blur") && <p className="hint">{t("pictureEffects.blurHint")}</p>}
    </fieldset>
  );
}
