import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { FolderOpen, Pencil, Trash2, ListTree, X } from "lucide-react";
import type { Action, Rule, Update, NodeInfo } from "./bridge";

type Exe = { name: string; path: string | null };
const initial: Rule = { id: "", target: "", action: "direct" };

export function Programs({
  rules,
  nodes,
  update,
  busy,
  fail,
}: {
  rules: Rule[];
  nodes: NodeInfo[];
  update: Update;
  busy: boolean;
  fail: (msg: string) => void;
}) {
  const [rule, set] = useState(initial);
  const [running, list] = useState<Exe[] | null>(null);
  const [query, search] = useState("");
  const [loading, wait] = useState(false);
  async function pick(file: boolean) {
    wait(true);
    try {
      if (file) {
        const target = await invoke<string | null>("browse_exe");
        if (target) set({ ...rule, target });
      } else {
        search("");
        list(await invoke<Exe[]>("processes"));
      }
    } catch (e) {
      fail(String(e));
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <div className="hint">
        Правила по процессам надёжно работают в режиме <strong>TUN</strong>.
        Полный путь имеет приоритет. Для Multi-Outbound выберите узел вместо
        proxy. Изменения действуют для новых соединений.
      </div>
      <form
        className="strip"
        onSubmit={async (e) => {
          e.preventDefault();
          if (await update({ kind: "saveRule", rule })) set(initial);
        }}
      >
        <input
          className="flex-1"
          aria-label="Имя или путь программы"
          placeholder="Имя процесса или путь к .exe"
          value={rule.target}
          onChange={(e) => set({ ...rule, target: e.target.value })}
        />
        <button disabled={loading} type="button" onClick={() => pick(false)}>
          <ListTree />
          Запущенные
        </button>
        <button disabled={loading} type="button" onClick={() => pick(true)}>
          <FolderOpen />
          Обзор
        </button>
        <select
          aria-label="Действие"
          className="mono max-w-44"
          value={rule.node ?? rule.action}
          onChange={(e) => {
            const value = e.target.value;
            set(
              nodes.some((n) => n.id === value)
                ? { ...rule, action: "proxy", node: value }
                : { ...rule, action: value as Action, node: undefined },
            );
          }}
        >
          {["direct", "proxy", "block"].map((a) => (
            <option key={a}>{a}</option>
          ))}
          <optgroup label="Узел">
            {nodes.map((n) => (
              <option key={n.id} value={n.id}>
                {n.group} · {n.name}
              </option>
            ))}
          </optgroup>
        </select>
        <button className="primary" disabled={!rule.target.trim() || busy}>
          {rule.id ? "Сохранить" : "Добавить"}
        </button>
        {rule.id && (
          <button
            type="button"
            onClick={() => set(initial)}
            title="Отменить правку"
          >
            <X />
          </button>
        )}
      </form>
      {running && (
        <section className="picker">
          <div className="strip">
            <input
              autoFocus
              className="flex-1"
              placeholder="Поиск среди запущенных программ"
              value={query}
              onChange={(e) => search(e.target.value)}
            />
            <button onClick={() => list(null)}>Закрыть</button>
          </div>
          <div className="overflow-auto">
            {running
              .filter((p) =>
                (p.name + " " + (p.path ?? ""))
                  .toLowerCase()
                  .includes(query.toLowerCase()),
              )
              .map((p) => (
                <button
                  key={p.name + p.path}
                  className="process"
                  onClick={() => {
                    set({ ...rule, target: p.path || p.name });
                    list(null);
                  }}
                >
                  <strong>{p.name}</strong>
                  <span className="truncate">
                    {p.path || "Доступно только имя"}
                  </span>
                </button>
              ))}
          </div>
        </section>
      )}
      <div className="gridline rules head">
        <span>Программа</span>
        <span>Совпадение</span>
        <span>Действие</span>
        <span />
      </div>
      <div className="scroll">
        {rules.map((r) => (
          <div className="gridline rules" key={r.id}>
            <strong className="truncate" title={r.target}>
              {r.target}
            </strong>
            <span>{/[\\/]/.test(r.target) ? "Полный путь" : "Имя"}</span>
            <code
              className="truncate"
              title={nodes.find((n) => n.id === r.node)?.name}
            >
              {nodes.find((n) => n.id === r.node)?.name ?? r.action}
            </code>
            <div className="flex justify-end">
              <button
                className="icon"
                title="Изменить правило"
                onClick={() => set(r)}
              >
                <Pencil />
              </button>
              <button
                className="icon"
                title="Удалить правило"
                disabled={busy}
                onClick={async () => {
                  if (
                    (await update({ kind: "deleteRule", id: r.id })) &&
                    rule.id === r.id
                  )
                    set(initial);
                }}
              >
                <Trash2 />
              </button>
            </div>
          </div>
        ))}
        {!rules.length && (
          <div className="empty">
            <strong>Нет правил для программ</strong>Выберите запущенный процесс
            или введите имя файла.
          </div>
        )}
      </div>
    </>
  );
}
