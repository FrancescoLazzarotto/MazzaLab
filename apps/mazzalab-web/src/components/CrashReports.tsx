import { useCallback, useEffect, useState } from "react";
import type { CrashReport, ShowConnection } from "../api/connection";
import { useI18n } from "../i18n";
import { Icon } from "./icons";

/** The reports a fault left beside the show. Nothing is sent from here: to have a fault looked at, download the report and send it. */
export function CrashReports({ connection, canEdit }: { connection: ShowConnection; canEdit: boolean }) {
  const { t } = useI18n();
  const [reports, setReports] = useState<CrashReport[] | null>(null);
  const load = useCallback(() => {
    connection.crashes().then(setReports, () => setReports([]));
  }, [connection]);
  useEffect(load, [load]);
  if (!reports || reports.length === 0) return null;
  return (
    <section className="crash-reports">
      <h3>{t("crash.title")}</h3>
      <p className="hint">{t("crash.hint")}</p>
      <ul>
        {reports.map((report) => (
          <li key={report.name}>
            <a href={connection.crashUrl(report.name)} download={report.name}>
              {report.name}
            </a>
            <span className="crash-summary">{report.summary}</span>
            {canEdit && (
              <button className="icon-button quiet" title={t("action.delete")} onClick={() => connection.deleteCrash(report.name).then(load, load)}>
                <Icon name="trash" size={13} />
              </button>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
