import { useEffect, useState } from "react";
import { ChevronRight, X } from "lucide-react";
import { bytes, type Snapshot, type Update } from "./bridge";
import "./tools.css";

export type ConnectionInfo = {
  id: string;
  path: string;
  host: string;
  source: string | null;
  destination: string | null;
  sourcePort: string | number | null;
  destinationPort: string | number | null;
  network: string | null;
  inbound: string | null;
  start: string | null;
  rule: string | null;
  rulePayload: string | null;
  chains: string[] | null;
  down: number;
  up: number;
};

function address(host: string | null, port: string | number | null) {
  if (!host) return "—";
  if (!port) return host;
  return (host.includes(":") ? "[" + host + "]" : host) + ":" + port;
}

type Props = { state: Snapshot; busy: boolean; update: Update };

export function Connections({ state, busy, update }: Props) {
  const [selected, select] = useState<ConnectionInfo>();
  const rows = state.stats?.connections ?? [];
  const live = selected && rows.find((c) => c.id === selected.id);
  // Keep the last observed counters available when a short-lived connection closes.
  useEffect(() => {
    if (live) select(live);
  }, [live]);
  const item = live || selected;
  const fields = item && [
    ["Программа", item.path],
    [
      "Назначение",
      address(item.host || item.destination, item.destinationPort),
    ],
    ["Источник", address(item.source, item.sourcePort)],
    ["Адрес назначения", address(item.destination, item.destinationPort)],
    [
      "Транспорт",
      [item.network?.toUpperCase(), item.inbound].filter(Boolean).join(" · "),
    ],
    ["Открыто", item.start ? new Date(item.start).toLocaleString("ru-RU") : ""],
    ["Правило", [item.rule, item.rulePayload].filter(Boolean).join(" · ")],
    [
      "Маршрут",
      item.chains
        ?.map((id) => state.nodes.find((n) => n.id === id)?.name || id)
        .join(" → "),
    ],
    ["Трафик", "↓ " + bytes(item.down) + "   ↑ " + bytes(item.up)],
    ["ID", item.id],
  ];
  return (
    <>
      <div className="gridline connections head">
        <span>Программа</span>
        <span>Назначение</span>
        <span>Трафик</span>
        <span>Быстрое правило</span>
      </div>
      <div className="scroll">
        {rows.map((c) => (
          <div
            key={c.id}
            className={
              "gridline connections " + (c.id === item?.id ? "selected" : "")
            }
          >
            <button
              className="inspect-row"
              aria-expanded={item?.id === c.id}
              onClick={() => select(item?.id === c.id ? undefined : c)}
            >
              <strong
                className="flex items-center gap-1 min-w-0"
                title={c.path}
              >
                <ChevronRight />
                <span className="truncate">
                  {c.path.split(/[\\/]/).pop() || "Не определена"}
                </span>
              </strong>
              <span className="truncate" title={c.host || c.destination || ""}>
                {c.host || c.destination || "—"}
              </span>
              <code>{bytes(c.down + c.up)}</code>
            </button>
            <div className="flex gap-1">
              {(["direct", "proxy"] as const).map((action) => (
                <button
                  className="mono"
                  key={action}
                  disabled={!c.path || busy}
                  onClick={() =>
                    update({
                      kind: "saveRule",
                      rule: { id: "", target: c.path, action },
                    })
                  }
                >
                  {action}
                </button>
              ))}
            </div>
          </div>
        ))}
        {!rows.length && (
          <div className="empty">
            <strong>Нет активных соединений</strong>
            Идентификация программ надёжно работает в режиме TUN.
          </div>
        )}
      </div>
      {item && (
        <section className="inspector" aria-label="Сведения о соединении">
          <div className="flex items-center gap-3">
            <strong>Сведения о соединении</strong>
            <small>{live ? "Активно" : "Последние данные"}</small>
            <button
              className="icon ml-auto"
              aria-label="Закрыть сведения"
              onClick={() => select(undefined)}
            >
              <X />
            </button>
          </div>
          <dl>
            {fields?.map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd className="mono">{value || "—"}</dd>
              </div>
            ))}
          </dl>
        </section>
      )}
    </>
  );
}
