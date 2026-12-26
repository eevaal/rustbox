import { useState } from "react";
import { RefreshCw, Trash2 } from "lucide-react";
import type { Snapshot, Profile, Update } from "./bridge";
import { names } from "./Preferences";

type Props = { state: Snapshot; update: Update; busy: boolean };

export function RoutingSettings({ state, update, busy }: Props) {
  const [domain, edit] = useState("");
  const [pool, choose] = useState(state.policy.pool);
  const off = state.mode === "Off";
  const active = state.policy.pool.length;
  return (
    <section className="scroll">
      <div className="preference">
        <div>
          <strong>AutoRoute · {names[state.profile]}</strong>
          <p>
            Введите домен. RustBox проверит сайт по HTTPS через VPN и запомнит
            рабочий узел. Каждые 5 минут маршрут проверяется снова. Правила
            программ и адресов имеют приоритет.
          </p>
        </div>
      </div>
      <form
        className="strip"
        onSubmit={async (e) => {
          e.preventDefault();
          if (await update({ kind: "autoRoute", domain })) edit("");
        }}
      >
        <input
          aria-label="Домен сайта"
          className="flex-1"
          placeholder="example.org"
          value={domain}
          onChange={(e) => edit(e.target.value)}
        />
        {off && <small>Включите Proxy или TUN</small>}
        <button className="primary" disabled={busy || off || !domain.trim()}>
          Подобрать маршрут
        </button>
      </form>
      {Object.entries(state.policy.sites).map(([host, id]) => (
        <div className="strip" key={host}>
          <code className="flex-1 truncate" title={host}>
            {host}
          </code>
          <span className="flex-1 truncate">
            {state.nodes.find((n) => n.id === id)?.name}
          </span>
          <button
            title="Проверить заново"
            disabled={busy || off}
            onClick={() => update({ kind: "autoRoute", domain: host })}
          >
            <RefreshCw />
          </button>
          <button
            title="Забыть маршрут"
            disabled={busy}
            onClick={() => update({ kind: "forgetSite", domain: host })}
          >
            <Trash2 />
          </button>
        </div>
      ))}
      <div className="preference">
        <div>
          <strong>
            Load Balancer · {active ? "включён (" + active + ")" : "выключен"}
          </strong>
          <p>
            Выберите от двух узлов. Новые соединения без явного правила
            распределяются по исходному порту. Действие proxy использует
            выбранный основной узел. Изменение списка перезапустит подключение.
          </p>
        </div>
        <div className="flex gap-2">
          {!!active && (
            <button
              disabled={busy}
              onClick={() => update({ kind: "balance", ids: [] })}
            >
              Выключить
            </button>
          )}
          <button
            className="primary"
            disabled={
              busy ||
              pool.length < 2 ||
              pool.join() === state.policy.pool.join()
            }
            onClick={() => update({ kind: "balance", ids: pool })}
          >
            Применить · {pool.length}
          </button>
        </div>
      </div>
      {state.nodes.length < 2 && (
        <p className="hint">Импортируйте минимум два узла.</p>
      )}
      {state.nodes.map((n) => (
        <label className="strip cursor-pointer !min-h-[38px]" key={n.id}>
          <input
            type="checkbox"
            disabled={busy}
            checked={pool.includes(n.id)}
            onChange={(e) =>
              choose(
                e.target.checked
                  ? [...pool, n.id]
                  : pool.filter((id) => id !== n.id),
              )
            }
          />
          <span className="flex-1 truncate">{n.name}</span>
          <small>{n.group}</small>
          <code>{n.protocol}</code>
        </label>
      ))}
    </section>
  );
}

export function NetworkSettings({ state, update, busy }: Props) {
  const { link, sharing } = state;
  const [user, setUser] = useState(sharing?.username ?? "rustbox");
  const [password, setPassword] = useState("");
  const [port, setPort] = useState(String(sharing?.port ?? 1080));
  return (
    <section className="scroll">
      <label className="preference">
        <div>
          <strong>
            Smart Kill Switch ·{" "}
            {state.guarded
              ? "защита активна"
              : state.killSwitch
                ? "при подключении"
                : "выключен"}
          </strong>
          <p>
            Требуются права администратора. В Proxy и TUN блокирует выход в
            обход VPN, даже после сбоя движка. При сбое исключения direct
            действуют только для полных путей .exe. Блокировка снимается при
            выборе Off или выходе из RustBox. В TUN запросы DNS приложений идут
            через VPN к Cloudflare (DoH).
          </p>
        </div>
        <input
          type="checkbox"
          checked={state.killSwitch}
          disabled={busy}
          onChange={(e) =>
            update({ kind: "killSwitch", enabled: e.target.checked })
          }
        />
      </label>
      <div className="preference">
        <div className="min-w-0">
          <strong>Network Awareness</strong>
          <p>
            При смене сети Windows автоматически включается связанный профиль.
            Назначение применяется сразу. Режим Off сохраняется.
          </p>
          <div className="truncate">
            {link?.name ?? "Нет активной сети Wi-Fi или Ethernet"}
          </div>
        </div>
        {link && (
          <select
            aria-label="Профиль текущей сети"
            disabled={busy}
            value={state.networks[link.name] ?? ""}
            onChange={(e) =>
              update({
                kind: "network",
                name: link.name,
                profile: (e.target.value || null) as Profile | null,
              })
            }
          >
            <option value="">Без привязки</option>
            {Object.entries(names).map(([id, name]) => (
              <option key={id} value={id}>
                {name}
              </option>
            ))}
          </select>
        )}
      </div>
      {Object.entries(state.networks)
        .filter(([name]) => name !== link?.name)
        .map(([name, profile]) => (
          <div className="strip" key={name}>
            <span className="flex-1 truncate">{name}</span>
            <span>{names[profile]}</span>
            <button
              disabled={busy}
              title="Удалить привязку"
              onClick={() => update({ kind: "network", name, profile: null })}
            >
              <Trash2 />
            </button>
          </div>
        ))}
      <div className="preference">
        <div>
          <strong>Proxy Sharing · HTTP / SOCKS5</strong>
          <p>
            Доступ через основной узел только из текущей подсети. Используйте
            доверенную сеть и отдельный пароль. Авторизация прокси не шифруется.
            При смене сети раздача отключается.
          </p>
          {sharing ? (
            <code>
              {sharing.address}:{sharing.port} · {sharing.username} ·{" "}
              {state.mode === "Off" ? "ожидает подключения" : "включено"}
            </code>
          ) : (
            <code>{link?.address ?? "Нет частного IPv4"}</code>
          )}
        </div>
        {sharing && (
          <button
            disabled={busy}
            onClick={() => update({ kind: "sharing", settings: null })}
          >
            Отключить
          </button>
        )}
      </div>
      {link?.address && link.prefix && (
        <form
          className="strip"
          onSubmit={async (e) => {
            e.preventDefault();
            if (!link.address || !link.prefix) return;
            if (
              await update({
                kind: "sharing",
                settings: {
                  network: link.name,
                  address: link.address,
                  prefix: link.prefix,
                  port: Number(port),
                  username: user,
                  password,
                },
              })
            )
              setPassword("");
          }}
        >
          <input
            type="number"
            className="w-24 mono"
            aria-label="Порт"
            min={1024}
            max={65535}
            required
            value={port}
            onChange={(e) => setPort(e.target.value)}
          />
          <input
            className="flex-1"
            aria-label="Логин"
            autoComplete="off"
            required
            placeholder="Логин"
            value={user}
            onChange={(e) => setUser(e.target.value)}
          />
          <input
            className="flex-1"
            type="password"
            aria-label="Пароль"
            autoComplete="new-password"
            placeholder="Пароль от 12 символов"
            minLength={12}
            required
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
          <button
            className="primary"
            disabled={busy || !user.trim() || password.length < 12}
          >
            {sharing ? "Обновить" : "Включить раздачу"}
          </button>
        </form>
      )}
    </section>
  );
}
