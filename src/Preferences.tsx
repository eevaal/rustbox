import { useState } from "react";
import { Check, Copy } from "lucide-react";
import type { Snapshot, Profile, Theme, Update } from "./bridge";

type Props = { state: Snapshot; update: Update; busy: boolean };
export const names: Record<Profile, string> = {
  default: "Основной",
  games: "Игры",
  work: "Работа",
  browser: "Браузер",
};

export function Profiles({ state, update, busy }: Props) {
  const [copy, confirm] = useState<Profile>();
  return (
    <section className="scroll">
      <p className="hint">
        У каждого профиля свой узел, правила и Auto Failover. Подписки и
        избранное общие. При смене профиля активное подключение перезапустится в
        текущем режиме.
      </p>
      <div className="gridline profiles head">
        <span>Профиль</span>
        <span>Узел</span>
        <span>Программы</span>
        <span>Маршруты</span>
        <span>Failover</span>
        <span />
      </div>
      {state.profiles.map((p) => {
        const current = state.profile === p.profile;
        const server = state.nodes.find((n) => n.id === p.selected);
        return (
          <div
            key={p.profile}
            className={"gridline profiles" + (current ? " selected" : "")}
          >
            <button
              className="node"
              disabled={busy || current}
              onClick={() => update({ kind: "profile", profile: p.profile })}
            >
              {current ? <Check /> : <span className="w-4" />}
              <strong>{names[p.profile]}</strong>
            </button>
            <span className="truncate" title={server?.name}>
              {server?.name ?? "Не выбран"}
            </span>
            <code>{p.rules}</code>
            <code>{p.routes}</code>
            <span>{p.autoFailover ? "Вкл" : "Выкл"}</span>
            {!current && (
              <button
                className="bare"
                disabled={busy}
                onClick={() => confirm(p.profile)}
              >
                <Copy /> Копировать сюда
              </button>
            )}
          </div>
        );
      })}
      {copy && (
        <div className="strip">
          <span className="flex-1">
            Заменить настройки профиля «{names[copy]}» копией профиля «
            {names[state.profile]}»?
          </span>
          <button
            disabled={busy}
            onClick={async () => {
              if (await update({ kind: "copyProfile", profile: copy }))
                confirm(undefined);
            }}
          >
            Заменить
          </button>
          <button onClick={() => confirm(undefined)}>Отмена</button>
        </div>
      )}
    </section>
  );
}

const colors = ["#030C13", "#252F38", "#4B5862", "#AEB1B5", "#DBD3C8"];
const roles: Record<keyof Theme, string> = {
  bg: "Фон",
  surface: "Рабочая поверхность",
  line: "Границы",
  text: "Текст и выбор",
  muted: "Вторичный текст",
};
const presets: Record<string, Theme> = {
  Стандартная: { bg: 0, surface: 1, line: 2, muted: 3, text: 4 },
  Светлая: { bg: 4, surface: 3, line: 2, muted: 1, text: 0 },
  Контрастная: { bg: 0, surface: 0, line: 3, muted: 4, text: 4 },
};
export function applyTheme(theme: Theme) {
  for (const [key, index] of Object.entries(theme)) {
    document.documentElement.style.setProperty("--" + key, colors[index]);
  }
}

export function ThemeEditor({ state, update, busy }: Props) {
  const theme = state.theme;
  const save = (next: Theme) => update({ kind: "theme", theme: next });
  const fields = Object.keys(roles) as (keyof Theme)[];
  return (
    <section className="scroll">
      <div className="strip">
        {Object.entries(presets).map(([title, preset]) => (
          <button
            key={title}
            disabled={busy}
            aria-pressed={fields.every((key) => theme[key] === preset[key])}
            onClick={() => save(preset)}
          >
            {title}
          </button>
        ))}
      </div>
      <p className="hint">
        Выберите цвет для каждого элемента. «Стандартная» вернёт исходную
        палитру.
      </p>
      {fields.map((key) => (
        <div
          key={key}
          role="group"
          aria-label={roles[key]}
          className="theme-row"
        >
          <span>{roles[key]}</span>
          {colors.map((hex, i) => {
            const background = key === "bg" || key === "surface";
            const allowed =
              key === "line"
                ? i !== theme.bg && i !== theme.surface
                : i !== 2 &&
                  i < 2 === (background ? theme.bg < 2 : theme.text < 2);
            const selected = i === theme[key];
            return (
              <button
                key={hex}
                title={roles[key] + " · " + hex}
                aria-pressed={selected}
                disabled={busy || !allowed}
                className="swatch"
                style={{
                  backgroundColor: hex,
                  color: i < 3 ? colors[4] : colors[0],
                }}
                onClick={() =>
                  save({
                    ...theme,
                    [key]: i,
                    ...(background && theme.line === i ? { line: 2 } : {}),
                  })
                }
              >
                {selected && <Check />}
                <code>{hex}</code>
              </button>
            );
          })}
        </div>
      ))}
    </section>
  );
}
