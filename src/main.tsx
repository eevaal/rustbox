import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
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
  Star,
  Trash2,
  X,
} from "lucide-react";
import {
  bytes,
  type Change,
  type Group,
  type Profile,
  type Snapshot,
} from "./bridge";
import { Profiles, ThemeEditor, applyTheme, names } from "./Preferences";
import { Diagnostics } from "./Diagnostics";
import { Connections } from "./Connections";
import { RuleEditor } from "./RuleEditor";
import { Subscriptions } from "./Subscriptions";
import { Programs } from "./Programs";
import { NetworkSettings, RoutingSettings } from "./NetworkSettings";
import { Traffic } from "./Traffic";
import "./styles.css";

const groups = ["Default", "VPN"] as const;
const tabs = [
  "Узлы",
  "Правила",
  "Соединения",
  "Трафик",
  "Диагностика",
  "Настройки",
] as const;
const settings = [
  "Основные",
  "Сеть",
  "Профили",
  "Подписки",
  "Оформление",
] as const;
const ruleTabs = ["Программы", "Маршрутизация", "Автовыбор"] as const;

function App() {
  const [state, show] = useState<Snapshot>();
  const [tab, open] = useState<(typeof tabs)[number]>("Узлы");
  const [section, configure] = useState<(typeof settings)[number]>("Основные");
  const [editor, edit] = useState<(typeof ruleTabs)[number]>("Программы");
  const [favorites, starred] = useState(false);
  const [group, choose] = useState<Group>("Default");
  const [query, search] = useState("");
  const [protocol, filter] = useState("");
  const [offline, hide] = useState(false);
  const [sort, order] = useState("");
  const [logs, toggle] = useState(false);
  const [importing, expand] = useState(false);
  const [url, setUrl] = useState("");
  const [draft, setDraft] = useState<{ url: string; group: Group }>();
  const [busy, wait] = useState(false);
  const [upgrade, setUpgrade] = useState("");
  const [upgradeMessage, setUpgradeMessage] = useState("");
  const [testing, test] = useState(false);
  const [error, fail] = useState("");
  const [notice, notify] = useState("");
  const [remove, confirm] = useState("");
  const log = useRef<HTMLPreElement>(null);
  const sequence = useRef(0);
  useLayoutEffect(() => {
    if (state) applyTheme(state.theme);
  }, [state?.theme]);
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
      if (change.kind === "copyProfile")
        notify(
          "Настройки скопированы в профиль «" + names[change.profile] + "»",
        );
      if (change.kind === "recover")
        notify("Проверены DNS и маршруты RustBox. Кэш DNS очищен.");
      if (change.kind === "import") {
        setUrl("");
        expand(false);
        open("Узлы");
        search("");
        filter("");
        hide(false);
        starred(false);
        notify("Добавлено узлов — " + count);
      }
      if (change.kind === "saveRule")
        notify(
          "Правило сохранено · " +
            (state?.nodes.find((n) => n.id === change.rule.node)?.name ??
              change.rule.action),
        );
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
      (favorites ? n.favorite : n.group === group) &&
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
                notify("");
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
              {state.guarded && state.mode === "Off"
                ? "Сеть заблокирована · нажмите Off"
                : state.mode === "Off"
                  ? "Выбранный узел"
                  : (state.policy.pool.length
                      ? "Балансировка · " + state.policy.pool.length + " узл."
                      : "Активный узел") +
                    (state.guarded ? " · Защита вкл." : "")}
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
            Разовый импорт
          </button>
          <button
            type="button"
            onClick={() => {
              open("Настройки");
              configure("Подписки");
              expand(false);
              setDraft({ url, group });
              setUrl("");
            }}
          >
            Подписки
          </button>
        </form>
      )}
      {message && (
        <div role="status" className="message">
          {message}
        </div>
      )}
      {tab === "Трафик" && <Traffic state={state} />}
      {tab === "Диагностика" && (
        <Diagnostics state={state} update={update} busy={busy || testing} />
      )}
      {tab === "Настройки" && (
        <div className="groups flex items-center">
          {settings.map((item) => (
            <button
              key={item}
              aria-current={section === item}
              onClick={() => {
                configure(item);
                notify("");
              }}
            >
              {item}
            </button>
          ))}
        </div>
      )}
      {tab === "Настройки" && section === "Сеть" && (
        <NetworkSettings
          state={state}
          update={update}
          busy={busy || testing}
          key={state.link?.name}
        />
      )}
      {tab === "Настройки" && section === "Подписки" && (
        <Subscriptions
          state={state}
          update={update}
          busy={busy}
          draft={draft}
          consumed={() => setDraft(undefined)}
        />
      )}
      {tab === "Настройки" && section === "Профили" && (
        <Profiles
          key={state.profile}
          state={state}
          update={update}
          busy={busy}
        />
      )}
      {tab === "Настройки" && section === "Оформление" && (
        <ThemeEditor state={state} update={update} busy={busy} />
      )}
      {tab === "Настройки" && section === "Основные" && (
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
                При выборе «Свернуть в трей» выгружать WebView2. Подключение
                продолжит работать. Для открытия нажмите значок в трее.
                Несохранённый ввод пропадёт.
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
                aria-current={!favorites && group === g}
                onClick={() => {
                  choose(g);
                  starred(false);
                  confirm("");
                }}
              >
                {g}
                <code>{state.nodes.filter((n) => n.group === g).length}</code>
              </button>
            ))}
            <button
              aria-current={favorites}
              onClick={() => {
                starred(true);
                confirm("");
              }}
            >
              <Star /> Избранное{" "}
              <code>{state.nodes.filter((n) => n.favorite).length}</code>
            </button>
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
            <span />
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
                  className="icon favorite"
                  title={
                    n.favorite ? "Убрать из избранного" : "В избранное и в трей"
                  }
                  aria-label={"Избранное · " + n.name}
                  aria-pressed={n.favorite}
                  disabled={busy}
                  onClick={() =>
                    update({ kind: "favorite", id: n.id, enabled: !n.favorite })
                  }
                >
                  <Star fill={n.favorite ? "currentColor" : "none"} />
                </button>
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
                {favorites && !state.nodes.some((n) => n.favorite) ? (
                  <>
                    <strong>Избранное пока пусто</strong>Нажмите звезду рядом с
                    узлом, чтобы добавить его сюда и в меню трея.
                  </>
                ) : state.nodes.some((n) =>
                    favorites ? n.favorite : n.group === group,
                  ) ? (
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
      {tab === "Правила" && (
        <>
          <div className="groups flex items-center">
            {ruleTabs.map((t) => (
              <button
                key={t}
                aria-current={editor === t}
                onClick={() => edit(t)}
              >
                {t}
                <code>
                  {t === "Программы" ? state.rules.length : state.routes.length}
                </code>
              </button>
            ))}
          </div>
          {editor === "Автовыбор" ? (
            <RoutingSettings
              key={
                state.profile +
                state.policy.pool.join() +
                state.nodes.map((n) => n.id).join()
              }
              state={state}
              update={update}
              busy={busy || testing}
            />
          ) : editor === "Программы" ? (
            <Programs
              key={state.profile}
              rules={state.rules}
              nodes={state.nodes}
              update={update}
              busy={busy}
              fail={fail}
            />
          ) : (
            <RuleEditor
              key={state.profile}
              state={state}
              update={update}
              busy={busy}
            />
          )}
        </>
      )}
      {tab === "Соединения" && (
        <Connections state={state} update={update} busy={busy} />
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
        <label className="profile-picker flex items-center gap-2">
          Профиль
          <select
            value={state.profile}
            disabled={busy || testing}
            title="Смена профиля перезапустит активное подключение"
            onChange={(event) =>
              update({
                kind: "profile",
                profile: event.target.value as Profile,
              })
            }
          >
            {state.profiles.map(({ profile }) => (
              <option key={profile} value={profile}>
                {names[profile]}
              </option>
            ))}
          </select>
        </label>
        <span className="ml-auto truncate">
          {busy && !upgrade
            ? "Выполнение…"
            : tab === "Узлы"
              ? "Показано узлов · " + nodes.length
              : tab === "Правила"
                ? "Правил · " + (state.rules.length + state.routes.length)
                : tab === "Соединения"
                  ? "Соединений · " + (stats?.connections.length ?? 0)
                  : tab === "Трафик"
                    ? "Clash API · 60 с"
                    : tab === "Диагностика"
                      ? "Проверок · " + state.diagnostics.length
                      : "Настройки сохраняются автоматически"}
        </span>
      </footer>
    </main>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
