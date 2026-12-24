import { useCallback, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Channel, invoke } from "@tauri-apps/api/core";
import {
  Activity,
  ArrowDown,
  ArrowUp,
  Check,
  ChevronDown,
  ChevronUp,
  ClipboardPaste,
  Download,
  RefreshCw,
  Plus,
  Search,
  Server,
  SquareTerminal,
  Trash2,
  X,
} from "lucide-react";
import { bytes, type Change, type Group, type Snapshot } from "./bridge";
import { Programs } from "./Programs";
import { Traffic } from "./Traffic";
import "./styles.css";

const groups = ["Default", "VPN"] as const;
const tabs = [
  "Узлы",
  "Программы",
  "Соединения",
  "Трафик",
  "Настройки",
] as const;

function App() {
  const [state, show] = useState<Snapshot>();
  const [tab, open] = useState<(typeof tabs)[number]>("Узлы");
  const [group, choose] = useState<Group>("Default");
  const [query, search] = useState("");
  const [protocol, filter] = useState("");
  const [offline, hide] = useState(false);
  const [sort, order] = useState("");
  const [logs, toggle] = useState(false);
  const [importing, expand] = useState(false);
  const [url, setUrl] = useState("");
  const [busy, wait] = useState(false);
  const [upgrade, setUpgrade] = useState("");
  const [upgradeMessage, setUpgradeMessage] = useState("");
  const [testing, test] = useState(false);
  const [error, fail] = useState("");
  const [notice, notify] = useState("");
  const [remove, confirm] = useState("");
  const log = useRef<HTMLPreElement>(null);
  const sequence = useRef(0);
  const refresh = useCallback(async () => {
    const current = ++sequence.current;
    try {
      const result = await invoke<Snapshot>("snapshot", { logs });
      if (current === sequence.current) show(result);
    } catch (e) {
      fail(String(e));
    }
  }, [logs]);
  useEffect(() => {
    refresh();
    const timer = setInterval(refresh, 1000);
    return () => clearInterval(timer);
  }, [refresh]);
  const logText = state?.logs.join("\n");
  useEffect(() => {
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [logText]);
  async function update(change: Change) {
    setUpgradeMessage("");
    wait(true);
    fail("");
    notify("");
    confirm("");
    try {
      const count = await invoke<number>("update", { change });
      if (change.kind === "recover")
        notify("Проверены DNS и маршруты RustBox. Кэш DNS очищен.");
      if (change.kind === "import") {
        setUrl("");
        expand(false);
        open("Узлы");
        search("");
        filter("");
        hide(false);
        notify("Добавлено узлов — " + count);
      }
      if (change.kind === "saveRule")
        notify("Правило сохранено · " + change.rule.action);
      return true;
    } catch (e) {
      fail(String(e));
      return false;
    } finally {
      await refresh();
      wait(false);
    }
  }
  async function run(ids: string[]) {
    setUpgradeMessage("");
    test(true);
    fail("");
    notify("");
    try {
      await invoke("url_test", { ids });
    } catch (e) {
      fail(String(e));
    } finally {
      await refresh();
      test(false);
    }
  }
  async function installUpdate() {
    if (busy || testing || upgrade || !state) return;
    wait(true);
    fail("");
    notify("");
    setUpgradeMessage("");
    setUpgrade("Проверка…");
    const progress = new Channel<string>();
    progress.onmessage = setUpgrade;
    try {
      const installing = await invoke<boolean>("install_update", { progress });
      if (installing) return;
      setUpgradeMessage(
        "Установлена актуальная версия RustBox " + state.version,
      );
    } catch (e) {
      setUpgradeMessage(String(e));
    }
    setUpgrade("");
    wait(false);
  }
  if (!state)
    return <main className="p-4">{error || "Загрузка RustBox…"}</main>;
  const active = state.nodes.find((n) => n.id === state.selected);
  const stats = state.stats;
  const nodes = state.nodes.filter(
    (n) =>
      n.group === group &&
      (!protocol || n.protocol === protocol) &&
      (!offline || n.ping !== -1) &&
      [n.name, ...n.tags]
        .join(" ")
        .toLowerCase()
        .includes(query.trim().toLowerCase()),
  );
  const rank = (ms: number | null) => (ms === null || ms < 0 ? Infinity : ms);
  if (sort === "ping") nodes.sort((a, b) => rank(a.ping) - rank(b.ping));
  if (sort === "traffic") nodes.sort((a, b) => b.traffic - a.traffic);
  if (sort === "name") nodes.sort((a, b) => a.name.localeCompare(b.name));
  const message =
    upgradeMessage ||
    error ||
    state.error ||
    notice ||
    (tab !== "Настройки" && state.health && "Auto Failover · " + state.health);
  return (
    <main className="flex h-screen flex-col overflow-hidden">
      <header className="flex items-center">
        <h1 className="flex items-center gap-2">
          <Server size={19} />
          RustBox
        </h1>
        <nav className="flex h-full">
          {tabs.map((t) => (
            <button
              key={t}
              aria-current={t === tab}
              onClick={() => {
                open(t);
                expand(false);
              }}
            >
              {t}
            </button>
          ))}
        </nav>
        <button
          className="primary ml-auto"
          onClick={() => expand(!importing)}
          aria-expanded={importing}
        >
          {importing ? <X /> : <Plus />}Импорт
        </button>
      </header>
      <section className="status flex items-center">
        <div className="segment flex">
          {(["Off", "Proxy", "TUN"] as const).map((mode) => (
            <button
              key={mode}
              aria-pressed={mode === state.mode}
              disabled={busy || (!active && mode !== "Off")}
              onClick={() => update({ kind: "mode", mode })}
            >
              {mode}
            </button>
          ))}
        </div>
        <div className="flex flex-1 min-w-0 gap-3 items-center">
          <i
            className={
              "dot " +
              (state.error ? "error" : state.mode !== "Off" ? "on" : "")
            }
          />
          <div className="min-w-0">
            <small>
              {state.mode === "Off" ? "Выбранный узел" : "Активный узел"}
            </small>
            <strong className="block truncate" title={active?.name}>
              {active?.name || "Не выбран"}
            </strong>
          </div>
        </div>
        <div className="meter">
          <small>Загрузка</small>
          <code>
            <ArrowDown />
            {stats ? bytes(stats.rx) + "/с" : "—"}
          </code>
        </div>
        <div className="meter">
          <small>Отдача</small>
          <code>
            <ArrowUp />
            {stats ? bytes(stats.tx) + "/с" : "—"}
          </code>
        </div>
        <div className="meter">
          <small>За сеанс</small>
          <code>{stats ? bytes(stats.down + stats.up) : "—"}</code>
        </div>
      </section>
      {importing && (
        <form
          className="strip"
          onSubmit={(e) => {
            e.preventDefault();
            update({ kind: "import", group, url });
          }}
        >
          <select
            aria-label="Группа импорта"
            value={group}
            onChange={(e) => choose(e.target.value as Group)}
          >
            {groups.map((g) => (
              <option key={g}>{g}</option>
            ))}
          </select>
          <button
            type="button"
            disabled={busy}
            onClick={() => update({ kind: "import", group, url: null })}
          >
            <ClipboardPaste />
            Из буфера
          </button>
          <input
            className="flex-1"
            type="password"
            autoComplete="off"
            aria-label="URL подписки"
            placeholder="URL подписки"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
          />
          <button disabled={busy || !url.trim()}>
            <Download />
            Загрузить
          </button>
        </form>
      )}
      {message && (
        <div role="status" className="message">
          {message}
        </div>
      )}
      {tab === "Трафик" && <Traffic state={state} />}
      {tab === "Настройки" && (
        <div className="scroll">
          <label className="preference">
            <div>
              <strong>Auto Failover</strong>
              <p>
                Проверять узел каждые 15 секунд. После двух ошибок переключаться
                на доступный узел той же группы. Текущие соединения прервутся.
              </p>
              {state.health && <span role="status">{state.health}</span>}
            </div>
            <input
              type="checkbox"
              checked={state.autoFailover}
              disabled={busy}
              onChange={(e) =>
                update({ kind: "autoFailover", enabled: e.target.checked })
              }
            />
          </label>
          <label className="preference">
            <div>
              <strong>LightWeight Mode</strong>
              <p>
                При сворачивании выгружать WebView2 и оставлять RustBox в трее.
                Подключение продолжит работать. Для открытия нажмите значок в
                трее. Несохранённый ввод пропадёт.
              </p>
            </div>
            <input
              type="checkbox"
              checked={state.lightweight}
              disabled={busy}
              onChange={(e) =>
                update({ kind: "lightweight", enabled: e.target.checked })
              }
            />
          </label>
          <section className="preference">
            <div>
              <strong>Network Recovery</strong>
              <p>
                После сбоя RustBox автоматически очищает оставшиеся маршруты и
                настройки DNS своего туннеля. Для ручного восстановления
                выберите Off и запустите RustBox от имени администратора. Кэш
                DNS Windows будет очищен.
              </p>
            </div>
            <button
              disabled={busy || state.mode !== "Off"}
              onClick={() => update({ kind: "recover" })}
            >
              <RefreshCw /> Восстановить сеть
            </button>
          </section>
        </div>
      )}
      {tab === "Узлы" && (
        <>
          <div className="groups flex items-center">
            {groups.map((g) => (
              <button
                key={g}
                aria-current={group === g}
                onClick={() => {
                  choose(g);
                  confirm("");
                }}
              >
                {g}
                <code>{state.nodes.filter((n) => n.group === g).length}</code>
              </button>
            ))}
            <button
              className="ml-auto"
              onClick={() => run(nodes.map((n) => n.id))}
              disabled={busy || testing || !nodes.length}
            >
              <Activity />
              {testing ? "Проверка…" : "URL Test"}
            </button>
          </div>
          <div className="strip">
            <label className="search flex flex-1 min-w-0 items-center">
              <Search />
              <input
                type="search"
                value={query}
                onChange={(e) => search(e.target.value)}
                placeholder="Поиск по названию и тегам"
              />
            </label>
            <select
              value={protocol}
              onChange={(e) => filter(e.target.value)}
              aria-label="Протокол"
            >
              <option value="">Все протоколы</option>
              <option>VLESS</option>
              <option>Hysteria2</option>
            </select>
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                checked={offline}
                onChange={(e) => hide(e.target.checked)}
              />
              Скрыть недоступные
            </label>
            <select
              aria-label="Сортировка"
              value={sort}
              onChange={(e) => order(e.target.value)}
            >
              <option value="">Без сортировки</option>
              <option value="ping">Пинг ↑</option>
              <option value="traffic">Трафик ↓</option>
              <option value="name">Название ↑</option>
            </select>
          </div>
          <div className="gridline nodes head">
            <span>Название</span>
            <span>Протокол</span>
            <span>Группа</span>
            <span className="text-right">Пинг</span>
            <span className="text-right">Трафик</span>
            <span />
          </div>
          <div className="scroll">
            {nodes.map((n) => (
              <div
                key={n.id}
                className={
                  "gridline nodes " +
                  (n.id === state.selected ? "selected" : "")
                }
              >
                <button
                  className="node truncate"
                  title={[n.name, ...n.tags].join(" · ")}
                  disabled={busy}
                  onClick={() => update({ kind: "select", id: n.id })}
                >
                  {n.id === state.selected ? (
                    <Check />
                  ) : (
                    <span className="w-4 shrink-0" />
                  )}
                  <strong className="truncate">{n.name}</strong>
                  {n.tags.length > 0 && (
                    <small className="truncate">{n.tags.join(" · ")}</small>
                  )}
                </button>
                <code>{n.protocol}</code>
                <span>{n.group}</span>
                <button
                  className="ping mono"
                  title="Проверить узел"
                  disabled={testing || busy}
                  onClick={() => run([n.id])}
                >
                  {n.ping === null
                    ? "—"
                    : n.ping < 0
                      ? "Недоступен"
                      : n.ping + " мс"}
                </button>
                <code className="text-right">{bytes(n.traffic)}</code>
                {remove === n.id ? (
                  <div className="flex justify-end">
                    <button
                      title="Подтвердить удаление"
                      className="icon"
                      onClick={() => update({ kind: "remove", id: n.id })}
                    >
                      <Check />
                    </button>
                    <button
                      className="icon"
                      title="Отмена"
                      onClick={() => confirm("")}
                    >
                      <X />
                    </button>
                  </div>
                ) : (
                  <button
                    className="icon justify-self-end"
                    title="Удалить узел"
                    onClick={() => confirm(n.id)}
                  >
                    <Trash2 />
                  </button>
                )}
              </div>
            ))}
            {!nodes.length && (
              <div className="empty">
                {state.nodes.some((n) => n.group === group) ? (
                  <>
                    <strong>Нет совпадений</strong>
                    <button
                      onClick={() => {
                        filter("");
                        hide(false);
                        search("");
                      }}
                    >
                      Сбросить фильтры
                    </button>
                  </>
                ) : (
                  <>
                    <strong>В группе {group} пока нет узлов</strong>
                    <span>
                      Добавьте ссылки VLESS или Hysteria2 из буфера обмена или
                      загрузите подписку.
                    </span>
                    <div className="flex gap-2 mt-2">
                      <button
                        disabled={busy}
                        onClick={() =>
                          update({ kind: "import", group, url: null })
                        }
                      >
                        <ClipboardPaste />
                        Из буфера
                      </button>
                      <button onClick={() => expand(!importing)}>
                        {importing ? "Закрыть импорт" : "По URL подписки"}
                      </button>
                    </div>
                  </>
                )}
              </div>
            )}
          </div>
        </>
      )}
      {tab === "Программы" && (
        <Programs rules={state.rules} update={update} busy={busy} fail={fail} />
      )}
      {tab === "Соединения" && (
        <>
          <div className="gridline connections head">
            <span>Программа</span>
            <span>Назначение</span>
            <span>Трафик</span>
            <span>Быстрое правило</span>
          </div>
          <div className="scroll">
            {stats?.connections.map((c) => (
              <div className="gridline connections" key={c.id}>
                <strong className="truncate" title={c.path}>
                  {c.path.split(/[\\/]/).pop() || "Не определена"}
                </strong>
                <span className="truncate" title={c.host}>
                  {c.host}
                </span>
                <code>{bytes(c.down + c.up)}</code>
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
            {!stats?.connections.length && (
              <div className="empty">
                <strong>Нет активных соединений</strong>Идентификация программ
                надёжно работает в режиме TUN.
              </div>
            )}
          </div>
        </>
      )}
      {logs && <pre ref={log}>{logText || "Журнал пуст"}</pre>}
      <footer className="flex items-center">
        <button
          className="bare"
          aria-expanded={logs}
          onClick={() => toggle(!logs)}
        >
          <SquareTerminal />
          Журнал {logs ? <ChevronDown /> : <ChevronUp />}
        </button>
        <button
          className="bare upgrade"
          onClick={installUpdate}
          disabled={busy || testing}
          title="Проверить обновления и перезапустить RustBox, если доступна новая версия"
        >
          <RefreshCw />
          <span aria-live="polite">{upgrade || "Обновить"}</span>
          {!upgrade && <code>v{state.version}</code>}
        </button>
        <span className="ml-auto">
          {busy && !upgrade
            ? "Выполнение…"
            : tab === "Узлы"
              ? "Показано узлов · " + nodes.length
              : tab === "Программы"
                ? "Правил · " + state.rules.length
                : tab === "Соединения"
                  ? "Соединений · " + (stats?.connections.length ?? 0)
                  : tab === "Трафик"
                    ? "Clash API · 60 с"
                    : "Настройки сохраняются автоматически"}
        </span>
      </footer>
    </main>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
