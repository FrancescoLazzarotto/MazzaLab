import { useEffect, useRef } from "react";
import type { ShowConnection } from "../api/connection";
import type { Cue, Id, RunningCue } from "../api/types";
import { displayName, findCue } from "../cues";
import { formatTime } from "../format";
import { useI18n } from "../i18n";
import { NO_OTHERS, duckLabel, type OthersState } from "../others";
import { CueIcon, Icon } from "./icons";
import { meterFraction } from "./Meters";

/** What a playing sound gives the mix right now, as a thin bar under its progress. */
function CueLevel({ connection, cue }: { connection: ShowConnection; cue: Id }) {
  const bar = useRef<HTMLDivElement>(null);
  useEffect(
    () =>
      connection.onMeters(({ cues }) => {
        const element = bar.current;
        if (!element) return;
        const db = cues?.find(([id]) => id === cue)?.[1] ?? -60;
        element.style.width = `${meterFraction(db) * 100}%`;
        element.classList.toggle("hot", db > -3);
      }),
    [connection, cue],
  );
  return (
    <div className="cue-level" aria-hidden>
      <div ref={bar} />
    </div>
  );
}

export function ActiveCues({
  connection,
  running,
  cues,
  disabled = false,
  others = NO_OTHERS,
  onPause,
  onResume,
  onStop,
  onFadeOut,
}: {
  /** Where the levels of playing sounds come from; without it there are none. */
  connection?: ShowConnection;
  running: RunningCue[];
  cues: Cue[];
  disabled?: boolean;
  /** Which cues another cue is ducking or fading out. */
  others?: OthersState;
  onPause: (cue: Id) => void;
  onResume: (cue: Id) => void;
  onStop: (cue: Id) => void;
  /** Fades the sound out over the show's panic fade and stops it; nothing in the show changes. */
  onFadeOut: (cue: Id) => void;
}) {
  const { t } = useI18n();
  return (
    <section className="panel active">
      <h2>
        {t("active.title")}
        {running.length > 0 && <span className="count">{running.length}</span>}
      </h2>
      {running.length === 0 && <p className="placeholder">{t("active.none")}</p>}
      <ul>
        {running.map((run) => {
          const cue = findCue(cues, run.cue);
          if (!cue) return null;
          const fraction = run.length ? Math.min(1, run.elapsed / run.length) : null;
          const remaining = run.length !== null ? Math.max(0, run.length - run.elapsed) : null;
          const state = run.paused ? "paused" : run.phase;
          return (
            <li key={run.cue} className={state}>
              <div className="active-head">
                <span className="active-name">
                  <CueIcon type={cue.type} size={14} />
                  <span className="active-number">{cue.number ?? "–"}</span>
                  <span className="active-title">{displayName(cue)}</span>
                  {others.ducked.has(run.cue) && <span className="badge ducked">{duckLabel(others.ducked.get(run.cue) ?? 0)}</span>}
                  {others.fading.has(run.cue) && <span className="badge fading">{t("others.fading")}</span>}
                </span>
                <span className="active-buttons">
                  {run.paused ? (
                    <button className="icon-button" disabled={disabled} onClick={() => onResume(run.cue)} title={t("action.resume")}>
                      <Icon name="play" size={11} />
                    </button>
                  ) : (
                    <button className="icon-button" disabled={disabled} onClick={() => onPause(run.cue)} title={t("action.pause")}>
                      <Icon name="pause" size={11} />
                    </button>
                  )}
                  {(cue.type === "audio" || cue.type === "video") && (
                    <button className="active-fade" disabled={disabled} onClick={() => onFadeOut(run.cue)} title={t("active.fadeOutHint")}>
                      {t("active.fadeOut")}
                    </button>
                  )}
                  <button className="icon-button" disabled={disabled} onClick={() => onStop(run.cue)} title={t("action.stop")}>
                    <Icon name="stop" size={11} />
                  </button>
                </span>
              </div>
              <div className="progress" aria-hidden>
                <div
                  className={fraction === null ? "indeterminate" : undefined}
                  style={fraction === null ? undefined : { width: `${fraction * 100}%` }}
                />
              </div>
              {connection && (cue.type === "audio" || cue.type === "mic") && <CueLevel connection={connection} cue={run.cue} />}
              <div className="active-foot">
                <span>{formatTime(run.elapsed)}</span>
                <span className="active-state">{t(`phase.${state}`)}</span>
                <span>{remaining !== null ? `−${formatTime(remaining)}` : ""}</span>
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
