import { useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Check,
  Pencil,
  Plus,
  Trash2,
  X,
} from "lucide-react";
import type { Action, Snapshot, Update } from "./bridge";
import "./routing.css";

const targets = {
  domain: ["Домен", "www.example.org"],
  suffix: ["Домен и поддомены", "example.org"],
  cidr: ["IP или сеть", "192.168.1.0/24 или 2001:db8::/32"],
  any: ["Любой адрес", "Задайте протокол или порты"],
} as const;

export type RouteRule = {
  id: string;
  enabled: boolean;
  kind: keyof typeof targets;
  value: string;
  network: "any" | "tcp" | "udp";
  ports: string;
  action: Action;
};

export type RouteChange =
  | { op: "save"; rule: RouteRule }
  | { op: "enable"; id: string; enabled: boolean }
  | { op: "move"; id: string; up: boolean }
  | { op: "delete"; id: string };

const initial: RouteRule = {
  id: "",
  enabled: true,
  kind: "domain",
  value: "",
  network: "any",
  ports: "",
  action: "proxy",
};

export function RuleEditor({
  state,
  update,
  busy,
}: {
  state: Snapshot;
  update: Update;
  busy: boolean;
}) {
  const [rule, setRule] = useState(initial);
  const [remove, setRemove] = useState("");
  const apply = (action: RouteChange) => update({ kind: "route", action });
  const ready =
    rule.kind === "any"
      ? rule.network !== "any" || !!rule.ports.trim()
      : !!rule.value.trim();

  return (
    <>
      <div className="hint">
        Сначала действуют правила программ, затем первое совпадение в списке.
        {state.mode !== "Off" &&
          " Hot Reload применит изменения к новым соединениям."}
      </div>
      <form
        className="route-form"
        onSubmit={async (event) => {
          event.preventDefault();
          if (ready && !busy && (await apply({ op: "save", rule }))) {
            setRule(initial);
            setRemove("");
          }
        }}
      >
        <select
          aria-label="Тип адреса"
          value={rule.kind}
          disabled={busy}
          onChange={(event) => {
            const kind = event.target.value as RouteRule["kind"];
            setRule({ ...rule, kind, value: kind === "any" ? "" : rule.value });
          }}
        >
          {Object.entries(targets).map(([key, [label]]) => (
            <option key={key} value={key}>
              {label}
            </option>
          ))}
        </select>
        <input
          aria-label="Адрес назначения"
          disabled={busy || rule.kind === "any"}
          value={rule.value}
          placeholder={targets[rule.kind][1]}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setRule({ ...rule, value: event.target.value })}
        />
        <select
          aria-label="Действие"
          className="mono"
          disabled={busy}
          value={rule.action}
          onChange={(event) =>
            setRule({ ...rule, action: event.target.value as Action })
          }
        >
          <option value="direct">direct · напрямую</option>
          <option value="proxy">proxy · через узел</option>
          <option value="block">block · запретить</option>
        </select>
        <select
          aria-label="Протокол"
          disabled={busy}
          value={rule.network}
          onChange={(event) =>
            setRule({
              ...rule,
              network: event.target.value as RouteRule["network"],
            })
          }
        >
          <option value="any">Все протоколы</option>
          <option value="tcp">TCP</option>
          <option value="udp">UDP</option>
        </select>
        <input
          aria-label="Порты назначения"
          disabled={busy}
          value={rule.ports}
          placeholder="Все порты или 80, 443, 8000-8100"
          autoComplete="off"
          onChange={(event) => setRule({ ...rule, ports: event.target.value })}
        />
        <div className="flex gap-2">
          <button className="primary flex-1" disabled={busy || !ready}>
            {rule.id ? (
              <>
                <Check />
                Сохранить
              </>
            ) : (
              <>
                <Plus />
                Добавить
              </>
            )}
          </button>
          {rule.id && (
            <button
              className="icon"
              title="Отменить правку"
              type="button"
              disabled={busy}
              onClick={() => setRule(initial)}
            >
              <X />
            </button>
          )}
        </div>
      </form>
      <div className="gridline route-line head">
        <span>Вкл.</span>
        <span>Назначение</span>
        <span>Протокол и порты</span>
        <span>Действие</span>
        <span className="text-right">Порядок и правка</span>
      </div>
      <div className="scroll">
        {state.routes.map((r, index) => {
          const label = r.value || targets.any[0];
          const match = [
            r.network === "any" ? "Все" : r.network.toUpperCase(),
            r.ports,
          ]
            .filter(Boolean)
            .join(" · ");
          return (
            <div
              key={r.id}
              className={
                "gridline route-line" + (r.id === rule.id ? " selected" : "")
              }
            >
              <input
                type="checkbox"
                checked={r.enabled}
                aria-label={"Активно · " + label}
                disabled={busy || rule.id === r.id}
                onChange={(event) =>
                  apply({
                    op: "enable",
                    id: r.id,
                    enabled: event.target.checked,
                  })
                }
              />
              <div
                className="truncate"
                title={targets[r.kind][0] + " · " + label}
              >
                <strong>{label}</strong>
                {r.kind === "suffix" && <small> · с поддоменами</small>}
              </div>
              <code className="truncate" title={match}>
                {match}
              </code>
              <code>{r.action}</code>
              <div className="flex justify-end">
                {remove === r.id ? (
                  <>
                    <button
                      disabled={busy}
                      title="Подтвердить удаление"
                      onClick={async () => {
                        if (await apply({ op: "delete", id: r.id })) {
                          if (rule.id === r.id) setRule(initial);
                          setRemove("");
                        }
                      }}
                    >
                      <Check />
                      Удалить
                    </button>
                    <button
                      className="icon"
                      disabled={busy}
                      title="Отмена"
                      onClick={() => setRemove("")}
                    >
                      <X />
                    </button>
                  </>
                ) : (
                  <>
                    <button
                      className="icon"
                      title="Поднять правило"
                      disabled={busy || index === 0}
                      onClick={() => apply({ op: "move", id: r.id, up: true })}
                    >
                      <ArrowUp />
                    </button>
                    <button
                      className="icon"
                      title="Опустить правило"
                      disabled={busy || index === state.routes.length - 1}
                      onClick={() => apply({ op: "move", id: r.id, up: false })}
                    >
                      <ArrowDown />
                    </button>
                    <button
                      className="icon"
                      title="Изменить правило"
                      disabled={busy}
                      onClick={() => {
                        setRule(r);
                        setRemove("");
                      }}
                    >
                      <Pencil />
                    </button>
                    <button
                      className="icon"
                      title="Удалить правило"
                      disabled={busy}
                      onClick={() => setRemove(r.id)}
                    >
                      <Trash2 />
                    </button>
                  </>
                )}
              </div>
            </div>
          );
        })}
        {!state.routes.length && (
          <div className="empty">
            <strong>Нет правил маршрутизации</strong>
            Выберите адрес, протокол или порт и задайте действие.
          </div>
        )}
      </div>
    </>
  );
}
