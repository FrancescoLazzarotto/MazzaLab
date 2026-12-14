import { useI18n } from "../i18n";
import { CORNER_NAMES, DEFAULT_GAMMA, EDGES, MAX_BLEND, MAX_CORNER, MIN_CORNER, cornersOf, percent, withBlend, withCorner, withGamma, withGrid, type Projection } from "../projection";
import { CheckField, NumberField } from "./fields";
import { ProjectionCanvas } from "./ProjectionCanvas";

/** How a native stage lands on its projector: where its corners go, how its edges fade into a neighbour's, a grid to line up with. */
export function ProjectionFields({ projection, onChange }: { projection: Projection | undefined; onChange: (projection: Projection | undefined) => void }) {
  const { t } = useI18n();
  const corners = cornersOf(projection);
  return (
    <div className="projection-fields">
      <h4>{t("projection.corners")}</h4>
      <div className="projection-corners">
        {CORNER_NAMES.map((name, corner) => (
          <div className="projection-corner" key={name}>
            <span className="projection-name">{t(`projection.${name}`)}</span>
            <NumberField label="x %" value={percent(corners[corner][0])} min={MIN_CORNER / 10} step={0.1} onCommit={(value) => onChange(withCorner(projection, corner, 0, Math.min(value, MAX_CORNER / 10) * 10))} />
            <NumberField label="y %" value={percent(corners[corner][1])} min={MIN_CORNER / 10} step={0.1} onCommit={(value) => onChange(withCorner(projection, corner, 1, Math.min(value, MAX_CORNER / 10) * 10))} />
          </div>
        ))}
      </div>
      <h4>{t("projection.mesh")}</h4>
      <ProjectionCanvas projection={projection} onChange={onChange} />
      <h4>{t("projection.blend")}</h4>
      <div className="projection-blend">
        {EDGES.map((edge) => (
          <NumberField key={edge} label={t(`projection.${edge}`)} value={percent(projection?.blend?.[edge] ?? 0)} min={0} step={0.5} onCommit={(value) => onChange(withBlend(projection, edge, Math.min(value, MAX_BLEND / 10) * 10))} />
        ))}
        <NumberField label={t("projection.gamma")} value={(projection?.blend?.gamma ?? DEFAULT_GAMMA) / 100} min={1} step={0.1} onCommit={(value) => onChange(withGamma(projection, Math.min(value, 4) * 100))} />
      </div>
      <CheckField label={t("projection.grid")} checked={projection?.grid ?? false} onChange={(grid) => onChange(withGrid(projection, grid))} />
      <p className="hint">{t("projection.hint")}</p>
    </div>
  );
}
