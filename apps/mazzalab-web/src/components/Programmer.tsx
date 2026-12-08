import { useState } from "react";
import { useI18n } from "../i18n";
import { recordLines } from "../programmer";

/**
 * Light commands to try now, outside any cue: a line is run when sent and
 * kept in the list below, which can be written into the selected Light cue.
 */
export function Programmer({
  run,
  record,
}: {
  /** Runs the line now; rejects with what was wrong with it. */
  run: (line: string, fade: number) => Promise<void>;
  /** Writes lines into the selected Light cue; absent when there is none to write to. */
  record: ((lines: string[]) => void) | null;
}) {
  const { t } = useI18n();
  const [text, setText] = useState("");
  const [fade, setFade] = useState("0");
  const [sent, setSent] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const seconds = Math.max(0, Number.parseFloat(fade.replace(",", ".")) || 0);

  const send = () => {
    const line = text.trim();
    if (!line) return;
    setProblem(null);
    run(line, seconds).then(
      () => {
        setSent((lines) => recordLines(lines, [line]));
        setText("");
      },
      (error: unknown) => setProblem(error instanceof Error ? error.message : String(error)),
    );
  };
  return (
    <div className="programmer">
      <div className="row">
        <input
          type="text"
          className="programmer-line"
          value={text}
          placeholder="front wash @ 75"
          aria-label={t("programmer.line")}
          spellCheck={false}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") send();
          }}
        />
        <input type="text" inputMode="decimal" className="programmer-fade" value={fade} aria-label={t("programmer.fade")} title={t("programmer.fade")} onChange={(event) => setFade(event.target.value)} />
        <button onClick={send} disabled={text.trim() === ""}>
          {t("programmer.run")}
        </button>
      </div>
      {problem && <p className="hint warn">{problem}</p>}
      {sent.length > 0 && (
        <>
          <ul className="programmer-lines">
            {sent.map((line, index) => (
              <li key={`${index}:${line}`}>{line}</li>
            ))}
          </ul>
          <div className="row">
            <button
              disabled={record === null}
              title={record === null ? t("programmer.noCue") : undefined}
              onClick={() => {
                record?.(sent);
                setSent([]);
              }}
            >
              {t("programmer.record")}
            </button>
            <button className="quiet" onClick={() => setSent([])}>
              {t("programmer.clear")}
            </button>
          </div>
        </>
      )}
    </div>
  );
}
