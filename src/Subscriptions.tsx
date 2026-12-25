import { useEffect, useState } from "react";
import { Check, Pencil, Plus, RefreshCw, Trash2, X } from "lucide-react";
import type { Group, Snapshot, Update } from "./bridge";
import "./subscriptions.css";

type Settings = { name: string; group: Group; hours: number };
export type SubscriptionInfo = Settings & {
  id: string;
  count: number;
  updated: number;
  next: number | null;
  error: string | null;
};
export type SubscriptionAction =
  | ({ kind: "save"; id: string | null; url: string | null } & Settings)
  | { kind: "refresh"; id: string }
  | { kind: "remove"; id: string; keep: boolean };

const initial: Settings & { id: string | null; url: string } = {
  id: null,
  name: "",
  url: "",
  group: "Default",
  hours: 24,
};
const intervals = new Map([
  [0, "Вручную"],
  [1, "Каждый час"],
  [6, "Каждые 6 ч"],
  [12, "Каждые 12 ч"],
  [24, "Раз в сутки"],
  [72, "Раз в 3 дня"],
  [168, "Раз в неделю"],
]);
const date = new Intl.DateTimeFormat("ru-RU", {
  day: "2-digit",
  month: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
});

export function Subscriptions({
  state,
  update,
  busy,
  draft,
  consumed,
}: {
  state: Snapshot;
  update: Update;
  busy: boolean;
  draft?: { url: string; group: Group };
  consumed: () => void;
}) {
  const [form, edit] = useState<typeof initial | null>(null);
  const [remove, confirm] = useState("");
  const [keep, retain] = useState(true);
  const { subscriptions } = state;
  useEffect(() => {
    if (draft) {
      edit({ ...initial, ...draft });
      confirm("");
      consumed();
    }
  }, [draft, consumed]);
  async function send(action: SubscriptionAction) {
    if (await update({ kind: "subscription", action })) {
      edit(null);
      confirm("");
    }
  }
  return (
    <>
      <div className="strip">
        <small className="flex-1">
          Подписки обновляются, пока работает RustBox, в том числе в трее. При
          изменении состава узлов движок перезапустится.
        </small>
        <button
          disabled={busy || !!form}
          onClick={() => {
            confirm("");
            edit(initial);
          }}
        >
          <Plus />
          Добавить подписку
        </button>
      </div>
      {form && (
        <form
          className="subscription-editor"
          onSubmit={(event) => {
            event.preventDefault();
            send({ ...form, kind: "save", url: form.url.trim() || null });
          }}
        >
          <input
            type="text"
            aria-label="Название подписки"
            autoFocus
            maxLength={80}
            placeholder="Название"
            value={form.name}
            disabled={busy}
            onChange={(e) => edit({ ...form, name: e.target.value })}
          />
          <input
            type="password"
            autoComplete="off"
            aria-label="URL подписки"
            placeholder={form.id ? "Новый URL (необязательно)" : "URL подписки"}
            value={form.url}
            disabled={busy}
            onChange={(e) => edit({ ...form, url: e.target.value })}
          />
          <select
            aria-label="Группа узлов"
            value={form.group}
            disabled={busy}
            onChange={(e) => edit({ ...form, group: e.target.value as Group })}
          >
            <option>Default</option>
            <option>VPN</option>
          </select>
          <select
            aria-label="Интервал автообновления"
            value={form.hours}
            disabled={busy}
            onChange={(e) => edit({ ...form, hours: Number(e.target.value) })}
          >
            {Array.from(intervals, ([value, text]) => (
              <option value={value} key={value}>
                {text}
              </option>
            ))}
          </select>
          <button
            className="primary"
            disabled={
              busy || !form.name.trim() || (!form.id && !form.url.trim())
            }
          >
            {form.id ? "Сохранить" : "Загрузить"}
          </button>
          <button
            type="button"
            className="icon"
            title="Отмена"
            disabled={busy}
            onClick={() => edit(null)}
          >
            <X />
          </button>
          <small>
            Адрес сохраняется в зашифрованном хранилище Windows. Выберите
            «Вручную», чтобы отключить автообновление.
          </small>
        </form>
      )}
      <div className="gridline subscription-row head">
        <span>Подписка</span>
        <span>Группа</span>
        <span>Узлы</span>
        <span>Интервал</span>
        <span>Обновлено</span>
        <span>Следующая проверка</span>
        <span />
      </div>
      <div className="scroll">
        {subscriptions.map(
          ({ id, name, group, hours, updated, next, count, error }) => (
            <section key={id}>
              <div className="gridline subscription-row">
                <strong className="truncate" title={name}>
                  {name}
                </strong>
                <span>{group}</span>
                <code>{count}</code>
                <span>{intervals.get(hours)}</span>
                <code>{date.format(updated * 1000)}</code>
                <code>{next ? date.format(next * 1000) : "—"}</code>
                <div className="flex justify-end">
                  <button
                    className="icon"
                    title="Обновить сейчас"
                    disabled={busy || !!form || !!remove}
                    onClick={() => send({ kind: "refresh", id })}
                  >
                    <RefreshCw />
                  </button>
                  <button
                    className="icon"
                    title="Изменить подписку"
                    disabled={busy || !!form || !!remove}
                    onClick={() => edit({ id, name, group, hours, url: "" })}
                  >
                    <Pencil />
                  </button>
                  <button
                    className="icon"
                    title="Удалить подписку"
                    disabled={busy || !!form || !!remove}
                    onClick={() => {
                      retain(true);
                      confirm(id);
                    }}
                  >
                    <Trash2 />
                  </button>
                </div>
              </div>
              {error && (
                <div className="hint" role="status">
                  Не удалось обновить подписку. {error} Прежние узлы сохранены.
                </div>
              )}
              {remove === id && (
                <div className="strip">
                  <strong>Удалить подписку?</strong>
                  <label className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      checked={keep}
                      disabled={busy}
                      onChange={(e) => retain(e.target.checked)}
                    />
                    Оставить узлы в группе
                  </label>
                  <button
                    disabled={busy}
                    className="ml-auto"
                    onClick={() => send({ kind: "remove", id, keep })}
                  >
                    <Check />
                    {keep ? "Удалить подписку" : "Удалить вместе с узлами"}
                  </button>
                  <button disabled={busy} onClick={() => confirm("")}>
                    Отмена
                  </button>
                </div>
              )}
            </section>
          ),
        )}
        {!subscriptions.length && !form && (
          <div className="empty">
            <strong>Нет сохранённых подписок</strong>
            <span>
              Добавьте адрес и выберите, как часто проверять список узлов.
            </span>
          </div>
        )}
      </div>
    </>
  );
}
