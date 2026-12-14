import { useCallback, useEffect, useRef, useState } from "react";
import type { ShowConnection } from "../api/connection";
import { useI18n } from "../i18n";
import { BRIDGE, answer, decide, isPanelRequest, refusal, type PluginInfo, type PluginList, type PluginPanel } from "../pluginBridge";
import { Icon } from "./icons";

/** The pages that plugins add to the side bar, each in a sandbox that reaches the show only through the bridge. */
export function PluginPanels({ connection, revision }: { connection: ShowConnection; revision: number }) {
  const { t } = useI18n();
  const [list, setList] = useState<PluginList | null>(null);
  const load = useCallback(() => {
    connection.plugins().then(setList, () => setList(null));
  }, [connection]);
  useEffect(load, [load]);
  if (!list || (list.plugins.length === 0 && list.problems.length === 0)) return null;
  return (
    <>
      {list.plugins.flatMap((plugin) => plugin.panels.map((panel) => <PluginFrame key={`${plugin.id}/${panel.id}`} connection={connection} plugin={plugin} panel={panel} revision={revision} onReload={load} />))}
      {list.problems.length > 0 && (
        <section className="panel plugin-problems">
          <h2>{t("plugins.problems")}</h2>
          <ul>
            {list.problems.map((problem) => (
              <li key={problem.folder}>
                <strong>{problem.folder}</strong>: {problem.message}
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}

function PluginFrame({ connection, plugin, panel, revision, onReload }: { connection: ShowConnection; plugin: PluginInfo; panel: PluginPanel; revision: number; onReload: () => void }) {
  const { t } = useI18n();
  const frame = useRef<HTMLIFrameElement>(null);
  const [ready, setReady] = useState(false);

  // What the page asks for, answered only for this page (not for any window that posts).
  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      if (event.source !== frame.current?.contentWindow || !isPanelRequest(event.data)) return;
      const request = event.data;
      const reply = (message: unknown) => frame.current?.contentWindow?.postMessage(message, "*");
      const decision = decide(request, plugin);
      if (decision.kind === "snapshot") reply(answer(request.id, connection.getState().snapshot));
      else if (decision.kind === "refuse") reply(refusal(request.id, decision.error));
      else connection.send(decision.command as never).then(() => reply(answer(request.id)), (error: unknown) => reply(refusal(request.id, String(error))));
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [connection, plugin]);

  // The page is told when the show changes, and once when it has loaded.
  useEffect(() => {
    if (ready) frame.current?.contentWindow?.postMessage({ mazzalab: BRIDGE, event: "snapshot", snapshot: connection.getState().snapshot }, "*");
  }, [connection, ready, revision]);

  const trust = t(`plugins.trust.${plugin.trust}`);
  return (
    <section className="panel plugin-panel">
      <h2>
        {panel.title}
        <span className={`plugin-trust ${plugin.trust}`} title={plugin.description || plugin.name}>
          {trust}
        </span>
        <span className="media-actions">
          <button className="icon-button quiet" onClick={onReload} title={t("plugins.reload")}>
            <Icon name="restore" size={13} />
          </button>
        </span>
      </h2>
      {plugin.wants_control && !plugin.control && <p className="hint">{t("plugins.noControl")}</p>}
      <iframe ref={frame} title={`${plugin.name}: ${panel.title}`} src={connection.pluginUrl(panel.url)} sandbox="allow-scripts" referrerPolicy="no-referrer" onLoad={() => setReady(true)} />
    </section>
  );
}
