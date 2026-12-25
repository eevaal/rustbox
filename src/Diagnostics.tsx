import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Gauge, RefreshCw } from "lucide-react";
import { bytes, type Snapshot, type Update } from "./bridge";
import "./tools.css";

export type DiagnosticsInfo = {
  title: string;
  status: "ok" | "info" | "error";
  text: string;
}[];
type Speed = { bytes: number; seconds: number; mbps: number };
type Props = { state: Snapshot; busy: boolean; update: Update };
const labels = { ok: "В норме", info: "Сведения", error: "Ошибка" };

export function Diagnostics({ state, busy }: Props) {
  const [choice, choose] = useState("");
  const [running, run] = useState<"speed_test" | "diagnose">();
  const [message, notify] = useState("");
  const [speeds, save] = useState<Record<string, Speed>>({});
  const active = state.nodes.find((n) => n.id === state.selected);
  const target = state.nodes.find((n) => n.id === choice) || active;
  const result = target && speeds[target.id];

  async function check(command: "speed_test" | "diagnose") {
    run(command);
    notify("");
    try {
      if (command === "speed_test" && target) {
        const speed = await invoke<Speed>("speed_test", { id: target.id });
        save((previous) => ({ ...previous, [target.id]: speed }));
      } else {
        await invoke("diagnose");
        notify(
          "Проверка завершена · " + new Date().toLocaleTimeString("ru-RU"),
        );
      }
    } catch (error) {
      notify(String(error));
    } finally {
      run(undefined);
    }
  }
  return (
    <section className="scroll diagnostics">
      <div className="strip">
        <strong>Диагностика</strong>
        <span className="truncate" title={active?.name}>
          {active?.name || "Узел не выбран"}
        </span>
        <button
          className="ml-auto"
          disabled={busy || !!running || !active}
          onClick={() => check("diagnose")}
        >
          <RefreshCw />
          {running === "diagnose" ? "Проверка…" : "Проверить"}
        </button>
      </div>
      {state.diagnostics.map(({ title, status, text }) => (
        <div key={title} className="diagnostic-line">
          <strong>{title}</strong>
          <span className={status === "error" ? "font-semibold" : ""}>
            {labels[status]}
          </span>
          <span>{text}</span>
        </div>
      ))}
      <div className="hint">
        {state.mode === "Off"
          ? "В режиме Off ручная проверка запускает временный движок без изменения прокси Windows."
          : "Активный узел проверяется автоматически " +
            (state.autoFailover ? "каждые 15 секунд." : "раз в минуту.")}
      </div>
      <div className="strip">
        <strong>Speed Test</strong>
        <select
          className="flex-1"
          aria-label="Узел для проверки скорости"
          value={target?.id ?? ""}
          disabled={!!running || !target}
          onChange={(e) => choose(e.target.value)}
        >
          {!target && <option value="">Нет узлов</option>}
          {state.nodes.map((node) => (
            <option key={node.id} value={node.id}>
              {node.group} · {node.name}
            </option>
          ))}
        </select>
        <button
          disabled={busy || !!running || !target}
          onClick={() => check("speed_test")}
        >
          <Gauge />{" "}
          {running === "speed_test" ? "Загрузка…" : "Измерить скорость"}
        </button>
      </div>
      <div className="hint">
        Загрузка до 10 МБ с Cloudflare через выбранный узел. Лимит запроса — 15
        секунд. Активный узел не изменится.
      </div>
      {result && (
        <div className="strip" role="status">
          <span>Последний замер</span>
          <code>{result.mbps.toFixed(2)} Мбит/с</code>
          <code>
            {bytes(result.bytes)} за {result.seconds.toFixed(2)} с
          </code>
        </div>
      )}
      {message && (
        <div className="message" role="status">
          {message}
        </div>
      )}
    </section>
  );
}
