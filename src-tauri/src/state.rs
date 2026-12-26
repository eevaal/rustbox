use crate::{
    engine::{Engine, Log},
    model::{Data, Group, Mode, Result, Rule, err, import_source},
    recovery, windows,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs::{self, File},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

pub type Shared = Arc<Mutex<Core>>;
mod automation;
mod failover;
#[cfg(test)]
mod live_tests;
pub use automation::{observe_network, refresh_sites};
pub mod subscriptions;
pub mod tools;
pub use failover::check_health;

pub struct Core {
    pub data: Data,
    dir: PathBuf,
    _lock: File,
    engine: Option<Engine>,
    guard: Option<crate::guard::Guard>,
    link: Option<crate::network::Link>,
    log: Log,
    stats: Value,
    history: VecDeque<(Instant, u64, u64)>,
    health: failover::Health,
    error: Option<String>,
    saved: Instant,
    dirty: bool,
    closed: bool,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    Balance {
        ids: Vec<String>,
    },
    AutoRoute {
        domain: String,
    },
    ForgetSite {
        domain: String,
    },
    Network {
        name: String,
        profile: Option<crate::preferences::Profile>,
    },
    Sharing {
        settings: Option<crate::network::Sharing>,
    },
    KillSwitch {
        enabled: bool,
    },
    Favorite {
        id: String,
        enabled: bool,
    },
    Profile {
        profile: crate::preferences::Profile,
    },
    CopyProfile {
        profile: crate::preferences::Profile,
    },
    Theme {
        theme: crate::preferences::Theme,
    },
    Route {
        action: crate::routing::RouteChange,
    },
    Subscription {
        action: subscriptions::Action,
    },
    AutoFailover {
        enabled: bool,
    },
    Lightweight {
        enabled: bool,
    },
    Recover,
    Mode {
        mode: Mode,
    },
    Select {
        id: String,
    },
    Remove {
        id: String,
    },
    SaveRule {
        rule: Rule,
    },
    DeleteRule {
        id: String,
    },
    Import {
        group: Group,
        url: Option<String>,
    },
}

impl Core {
    pub fn open(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir).map_err(err)?;
        let lock = File::create(dir.join("rustbox.lock")).map_err(err)?;
        lock.try_lock().map_err(|_| "RustBox уже запущен")?;
        let path = dir.join("profiles.dat");
        let data = if path.try_exists().map_err(err)? {
            let mut stored = fs::read(path).map_err(err)?;
            serde_json::from_slice(&windows::profile_bytes(&mut stored, false)?).map_err(err)?
        } else {
            Data::default()
        };
        // Only clean our own interrupted rule-set workspaces under the app lock.
        for entry in fs::read_dir(&dir).map_err(err)?.flatten() {
            let name = entry.file_name();
            if name
                .to_str()
                .and_then(|s| s.strip_prefix("rules-"))
                .is_some_and(|suffix| {
                    suffix.len() == 6 && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
                })
                && entry.file_type().is_ok_and(|t| t.is_dir())
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        let _ = fs::remove_file(dir.join("config.json"));
        let _ = fs::remove_file(dir.join("rustbox-update.exe"));
        let mut core = Self {
            data,
            dir,
            _lock: lock,
            engine: None,
            guard: None,
            link: None,
            log: Log::default(),
            stats: Value::Null,
            history: VecDeque::new(),
            health: failover::Health::default(),
            error: None,
            saved: Instant::now(),
            dirty: false,
            closed: false,
        };
        if core.data.theme.validate().is_err() {
            core.data.theme = Default::default();
        }
        if let Err(e) = core.recover(false) {
            core.report(e);
        }
        Ok(core)
    }
    fn recover(&mut self, manual: bool) -> Result<()> {
        if self.engine.is_some() {
            return Err("Перед восстановлением сети включите Off".into());
        }
        if recovery::recover(&self.dir, manual)? {
            self.log.push("Выполнено восстановление сети".into());
        }
        Ok(())
    }
    fn save(&mut self) -> Result<()> {
        let tmp = self.dir.join("profiles.tmp");
        let mut bytes = serde_json::to_vec(&self.data).map_err(err)?;
        fs::write(&tmp, windows::profile_bytes(&mut bytes, true)?).map_err(err)?;
        windows::replace(&tmp, &self.dir.join("profiles.dat"))?;
        self.saved = Instant::now();
        self.dirty = false;
        Ok(())
    }
    pub fn mode(&self) -> Mode {
        self.engine.as_ref().map_or(Mode::Off, |e| e.mode)
    }
    pub fn report(&mut self, msg: String) {
        self.log.push(msg.clone());
        self.error = Some(msg)
    }
    pub fn view(&self, logs: bool) -> Value {
        let nodes: Vec<_> = self
            .data
            .nodes
            .iter()
            .map(|n| {
                json!({
                    "name":n.name,"protocol":n.protocol,"group":n.group,"tags":n.tags,
                    "id":n.id,"ping":n.ping,"traffic":n.traffic,"favorite":n.favorite
                })
            })
            .collect();
        let now = Instant::now();
        let history: Vec<_> = self
            .history
            .iter()
            .map(|(time, rx, tx)| (now.duration_since(*time).as_millis(), rx, tx))
            .filter(|(age, _, _)| *age <= 60_000)
            .collect();
        json!({"version":env!("CARGO_PKG_VERSION"),"nodes":nodes,"mode":self.mode(),"selected":self.data.selected,"rules":self.data.rules,
            "policy":self.data.policy,"link":self.link,"networks":self.data.networks,
            "killSwitch":self.data.kill_switch,"guarded":self.guard.is_some(),
            "sharing":self.data.sharing.as_ref().map(|s|json!({"address":s.address,"port":s.port,"username":s.username})),
            "autoFailover":self.data.auto_failover,"lightweight":self.data.lightweight,"history":history,
            "health":self.health.message,
            "profile":self.data.profiles.active,"profiles":self.data.profile_summaries(),
            "theme":self.data.theme,"routes":self.data.routes,
            "subscriptions":subscriptions::view(&self.data),"diagnostics":tools::diagnostics(self),
            "logs":if logs{self.log.lines()}else{vec![]},"stats":self.stats,"error":self.error})
    }

    fn detach(&mut self) {
        self.engine.take();
        self.stats = Value::Null;
        self.history.clear();
        self.health.reset();
    }
    fn stop(&mut self) -> Result<()> {
        let result = self.disconnect();
        self.guard = None;
        result
    }
    fn disconnect(&mut self) -> Result<()> {
        let mode = self.mode();
        self.detach();
        windows::set_proxy(None)?;
        recovery::finish(&self.dir, mode)
    }
    pub fn shutdown(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        let result = self.stop();
        if self.dirty {
            self.save()?
        }
        result
    }
    pub fn install(&mut self, launch: impl FnOnce() -> Result<()>) -> Result<()> {
        if self.closed {
            return Err("RustBox закрывается".into());
        }
        if self.dirty {
            self.save()?;
        }
        self.stop()?;
        launch()?;
        self.closed = true;
        Ok(())
    }
    fn connect(&mut self, mode: Mode) -> Result<()> {
        if mode == Mode::Off {
            return self.stop();
        }
        if mode == Mode::TUN && !windows::elevated()? {
            return Err("Для TUN нужны права администратора".into());
        }
        if self.data.kill_switch {
            self.guard = Some(crate::guard::Guard::install(&self.data, false)?);
        }
        if self.engine.is_some() {
            self.disconnect()?
        }
        if !self.data.kill_switch {
            self.guard = None;
        }
        if let Some(share) = &self.data.sharing {
            let link = crate::network::current()?.ok_or("Нет сети для раздачи прокси")?;
            if !link.matches(share) {
                return Err("Изменилась сеть. Отключите раздачу или задайте её заново".into());
            }
        }
        if mode == Mode::TUN {
            self.recover(false)?;
            recovery::arm(&self.dir, None)?;
        }
        let engine = Engine::launch(&self.dir, &self.data, mode, &self.log).inspect_err(|_| {
            if mode == Mode::TUN
                && let Err(e) = self.recover(false)
            {
                self.log.push(e);
            }
        })?;
        if mode == Mode::Proxy {
            recovery::arm(&self.dir, Some(engine.config.mixed))?;
            windows::set_proxy(Some(engine.config.mixed)).inspect_err(|_| {
                let _ = windows::set_proxy(None);
            })?;
        }
        if self.data.kill_switch && mode == Mode::TUN {
            self.guard = Some(crate::guard::Guard::install(&self.data, true)?);
        }
        self.engine = Some(engine);
        Ok(())
    }
    fn apply(&mut self, change: Change, body: Option<String>) -> Result<usize> {
        if self.closed {
            return Err("RustBox закрывается".into());
        }
        self.error = None;
        let mut next = self.data.clone();
        let mut count = 0;
        let live = matches!(
            change,
            Change::SaveRule { .. }
                | Change::DeleteRule { .. }
                | Change::Route { .. }
                | Change::ForgetSite { .. }
        );
        let reconnect = !matches!(
            change,
            Change::AutoFailover { .. }
                | Change::Network { .. }
                | Change::Lightweight { .. }
                | Change::Favorite { .. }
                | Change::Theme { .. }
                | Change::CopyProfile { .. }
        );
        match change {
            Change::AutoRoute { .. } => return Err("Требуется проверка сайта".into()),
            Change::ForgetSite { domain } => {
                next.policy.sites.remove(&domain).ok_or("Сайт не найден")?;
            }
            Change::Balance { ids } => {
                let unique: std::collections::HashSet<_> = ids.iter().collect();
                if ids.len() == 1
                    || unique.len() != ids.len()
                    || ids.iter().any(|id| !next.nodes.iter().any(|n| &n.id == id))
                {
                    return Err("Выберите минимум два разных узла".into());
                }
                next.policy.pool = ids;
            }
            Change::Network { name, profile } => {
                if let Some(profile) = profile {
                    if self.link.as_ref().is_none_or(|link| link.name != name) {
                        return Err("Сеть уже изменилась".into());
                    }
                    next.networks.insert(name, profile);
                    next.switch_profile(profile);
                    return self
                        .commit_data(next, self.data.profiles.active != profile)
                        .map(|_| 0);
                } else {
                    next.networks.remove(&name);
                }
            }
            Change::Sharing { settings } => {
                if let Some(share) = &settings {
                    share.subnet()?;
                    if !self.link.as_ref().is_some_and(|link| link.matches(share)) {
                        return Err("Выберите адрес текущей сети".into());
                    }
                }
                next.sharing = settings;
            }
            Change::KillSwitch { enabled } => {
                if enabled && !windows::elevated()? {
                    return Err("Запустите RustBox от имени администратора".into());
                }
                next.kill_switch = enabled;
                if !enabled && self.mode() == Mode::Off {
                    self.commit_data(next, false)?;
                    self.guard = None;
                    return Ok(0);
                }
            }
            Change::Subscription { .. } => {
                return Err("Для подписок требуется фоновое обновление".into());
            }
            Change::Favorite { id, enabled } => {
                next.nodes
                    .iter_mut()
                    .find(|node| node.id == id)
                    .ok_or("Узел не найден")?
                    .favorite = enabled;
            }
            Change::Theme { theme } => {
                theme.validate()?;
                next.theme = theme;
            }
            Change::Profile { profile } => {
                if profile == next.profiles.active {
                    return Ok(0);
                }
                next.switch_profile(profile);
            }
            Change::CopyProfile { profile } => next.copy_profile(profile)?,
            Change::Route { action } => crate::routing::apply(&mut next.routes, action)?,
            Change::Recover => {
                self.recover(true)?;
                return Ok(0);
            }
            Change::AutoFailover { enabled } => next.auto_failover = enabled,
            Change::Lightweight { enabled } => next.lightweight = enabled,
            Change::Mode { mode } => {
                self.connect(mode)?;
                return Ok(0);
            }
            Change::Select { id } => {
                if !next.nodes.iter().any(|n| n.id == id) {
                    return Err("Узел не найден".into());
                }
                next.selected = Some(id)
            }
            Change::Remove { id } => {
                next.nodes.retain(|n| n.id != id);
                if next.nodes.len() == self.data.nodes.len() {
                    return Err("Узел не найден".into());
                }
                if next.selected.as_ref() == Some(&id) {
                    next.selected = next.nodes.first().map(|n| n.id.clone())
                }
            }
            Change::SaveRule { rule } => next.upsert(rule)?,
            Change::DeleteRule { id } => {
                next.rules.retain(|r| r.id != id);
                if next.rules.len() == self.data.rules.len() {
                    return Err("Правило не найдено".into());
                }
            }
            Change::Import { group, .. } => {
                count = next.add(&body.ok_or("Нет подписки")?, group)?
            }
        }
        if live {
            self.commit_live(next)?
        } else {
            self.commit_data(next, reconnect)?;
        }
        Ok(count)
    }

    fn commit_live(&mut self, next: Data) -> Result<()> {
        if self.closed {
            return Err("RustBox закрывается".into());
        }
        let replacement = if self.guard.is_some() {
            Some(crate::guard::Guard::install(
                &next,
                self.mode() == Mode::TUN,
            )?)
        } else {
            None
        };
        let old = std::mem::replace(&mut self.data, next);
        if let Err(e) = self.save() {
            self.data = old;
            return Err(e);
        }
        if let Some(engine) = &self.engine
            && let Err(e) = engine.config.reload(&self.data, engine.mode)
        {
            self.data = old;
            self.save()?;
            return Err(e);
        }
        self.guard = replacement;
        Ok(())
    }

    pub(super) fn commit_data(&mut self, mut next: Data, reconnect: bool) -> Result<()> {
        if self.closed {
            return Err("RustBox закрывается".into());
        }
        next.repair_selections();
        let mode = self.mode();
        let prev = std::mem::replace(&mut self.data, next);
        if let Err(e) = self.save() {
            self.data = prev;
            return Err(e);
        }
        if mode == Mode::Off
            && self.guard.is_some()
            && self.data.kill_switch
            && prev.profiles.active != self.data.profiles.active
        {
            match crate::guard::Guard::install(&self.data, false) {
                Ok(guard) => self.guard = Some(guard),
                Err(e) => {
                    self.data = prev;
                    self.save()?;
                    return Err(e);
                }
            }
        }
        if prev.auto_failover != self.data.auto_failover {
            self.health.reset();
        }
        if reconnect && mode != Mode::Off {
            // Losing the last server during a subscription refresh is not a
            // user request to disarm the kill switch.
            let connection = if self.data.nodes.is_empty() {
                self.disconnect()
            } else {
                self.connect(mode)
            };
            if let Err(e) = connection {
                self.data = prev;
                let saved = self.save();
                if self.mode() == Mode::Off
                    && let Err(restore) = self.connect(mode)
                {
                    return Err(format!("{e} · Не удалось вернуть подключение — {restore}"));
                }
                saved?;
                return Err(e);
            }
        }
        Ok(())
    }
    fn account(&mut self, stats: &Value, bytes: u64) {
        if self.data.policy.pool.is_empty()
            && self.data.policy.sites.is_empty()
            && !self.data.rules.iter().any(|r| r.node.is_some())
        {
            if let Some(n) = self
                .data
                .nodes
                .iter_mut()
                .find(|n| Some(&n.id) == self.data.selected.as_ref())
            {
                n.traffic = n.traffic.saturating_add(bytes);
                self.dirty |= bytes > 0;
            }
            return;
        }
        // The aggregate cannot be attributed to a single server in multi-node
        // mode. Count observed per-connection deltas, ignoring direct traffic.
        let total = |c: &Value| {
            c["down"]
                .as_u64()
                .unwrap_or(0)
                .saturating_add(c["up"].as_u64().unwrap_or(0))
        };
        let prior: std::collections::HashMap<_, _> = self.stats["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| Some((c["id"].as_str()?, total(c))))
            .collect();
        let mut nodes: std::collections::HashMap<_, _> = self
            .data
            .nodes
            .iter_mut()
            .map(|n| (n.id.as_str(), &mut n.traffic))
            .collect();
        for c in stats["connections"].as_array().into_iter().flatten() {
            let Some(id) = c["id"].as_str() else { continue };
            let delta = total(c).saturating_sub(*prior.get(id).unwrap_or(&0));
            for tag in c["chains"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if let Some(counter) = nodes.get_mut(tag) {
                    **counter = counter.saturating_add(delta);
                    self.dirty |= delta > 0;
                    break;
                }
            }
        }
    }
    pub fn tick(&mut self) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        match engine.child.try_wait() {
            Ok(None) => match engine.sample() {
                Ok((stats, bytes)) => {
                    if self.history.len() >= 61 {
                        self.history.pop_front();
                    }
                    self.history.push_back((
                        Instant::now(),
                        stats["rx"].as_u64().unwrap(),
                        stats["tx"].as_u64().unwrap(),
                    ));
                    self.account(&stats, bytes);
                    self.stats = stats;
                    if self.dirty
                        && self.saved.elapsed().as_secs() >= 15
                        && let Err(e) = self.save()
                    {
                        self.report(e)
                    }
                }
                Err(e) => {
                    self.stats = Value::Null;
                    self.log.push(e)
                }
            },
            status => {
                self.detach();
                let mut message = format!("sing-box остановлен. {status:?}");
                if self.guard.is_some() {
                    message.push_str(
                        " · Smart Kill Switch активен. Для снятия блокировки выберите Off.",
                    );
                }
                if let Err(error) = self.recover(false) {
                    message.push_str(&format!(" · {error}"));
                }
                self.report(message)
            }
        }
    }
}

pub fn change(shared: &Shared, change: Change) -> Result<usize> {
    if let Change::AutoRoute { domain } = change {
        return automation::find_site(shared, &domain, false).map(|_| 0);
    }
    if let Change::Subscription { action } = change {
        return subscriptions::change(shared, action);
    }
    let body = if let Change::Import { ref url, .. } = change {
        Some(import_source(url.clone())?)
    } else {
        None
    };
    let mut core = shared.lock().map_err(err)?;
    core.apply(change, body)
        .inspect_err(|e| core.report(e.clone()))
}

pub fn test_nodes(shared: &Shared, ids: Vec<String>) -> Result<()> {
    let _guard = crate::updater::ENGINE_USE
        .try_lock()
        .map_err(|_| "Дождитесь окончания обновления или URL Test")?;
    let (api, temporary) = {
        let core = shared.lock().map_err(err)?;
        if core.closed {
            return Err("RustBox закрывается".into());
        }
        if ids.is_empty()
            || ids
                .iter()
                .any(|id| !core.data.nodes.iter().any(|n| &n.id == id))
        {
            return Err("Выберите узлы для URL Test".into());
        }
        if let Some(e) = &core.engine {
            (e.api.clone(), None)
        } else {
            let dir = core.dir.join(uuid::Uuid::new_v4().to_string());
            fs::create_dir(&dir).map_err(err)?;
            let mut local = core.data.clone();
            local.sharing = None;
            let e = Engine::launch(&dir, &local, Mode::Proxy, &core.log).inspect_err(|_| {
                let _ = fs::remove_dir(&dir);
            })?;
            (e.api.clone(), Some((dir, e)))
        }
    };
    let queue = Mutex::new(ids.into_iter());
    thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                loop {
                    let Some(id) = queue.lock().unwrap().next() else {
                        break;
                    };
                    if shared.lock().unwrap().closed {
                        break;
                    }
                    let result = api.test(&id);
                    let mut core = shared.lock().unwrap();
                    if let Err(e) = &result {
                        core.log.push(format!("URL Test {id} — {e}"))
                    }
                    if let Some(n) = core.data.nodes.iter_mut().find(|n| n.id == id) {
                        n.ping = Some(result.unwrap_or(-1));
                        core.dirty = true
                    }
                }
            });
        }
    });
    if let Some((dir, engine)) = temporary {
        drop(engine);
        let _ = fs::remove_dir(dir);
    }
    shared.lock().map_err(err)?.save()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_changes_round_trip_through_the_command_schema_and_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path().into()).unwrap();
        core.data = crate::model::fixture();
        let first = core.data.nodes[0].id.clone();
        let second = core.data.nodes[1].id.clone();
        let shared = Arc::new(Mutex::new(core));
        let send = |value| change(&shared, serde_json::from_value(value).unwrap()).unwrap();
        send(json!({"kind":"favorite","id":second,"enabled":true}));
        send(json!({"kind":"theme","theme":{"bg":4,"surface":3,"line":2,"text":0,"muted":1}}));
        send(json!({"kind":"profile","profile":"games"}));
        send(json!({"kind":"select","id":second}));
        send(json!({"kind":"route","action":{"op":"save","rule":{
            "id":"","enabled":true,"kind":"any","value":"","ports":"443","network":"udp","action":"block"
        }}}));
        send(json!({"kind":"copyProfile","profile":"work"}));
        send(json!({"kind":"profile","profile":"default"}));
        drop(shared);
        let mut core = Core::open(dir.path().into()).unwrap();
        let view = core.view(false);
        assert_eq!(view["selected"], first);
        assert_eq!(view["nodes"][1]["favorite"], true);
        assert_eq!(view["theme"]["bg"], 4);
        assert_eq!(view["routes"], json!([]));
        assert_eq!(view["rules"].as_array().unwrap().len(), 3);
        core.apply(
            Change::Profile {
                profile: crate::preferences::Profile::Work,
            },
            None,
        )
        .unwrap();
        assert!(core.data.rules.is_empty());
        assert_eq!(core.data.selected.as_ref(), Some(&second));
        let config = crate::config::Config::checked(dir.path(), &core.data, Mode::Proxy).unwrap();
        let content: Value =
            serde_json::from_slice(&fs::read(config.path.as_path()).unwrap()).unwrap();
        assert_eq!(content["route"]["rules"][0]["action"], "reject");
        assert_eq!(content["outbounds"][1]["default"], second);
    }

    #[test]
    fn options_and_recent_traffic_survive_window_recreation() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path().into()).unwrap();
        core.data = serde_json::from_value(json!({"nodes":[],"rules":[],"selected":null})).unwrap();
        assert!(!core.data.auto_failover && !core.data.lightweight);
        core.data = crate::model::fixture();
        let engine = Engine::launch(dir.path(), &core.data, Mode::Proxy, &core.log).unwrap();
        let pid = engine.child.id();
        core.engine = Some(engine);
        core.history
            .push_back((Instant::now() - std::time::Duration::from_secs(65), 1, 2));
        core.tick();
        core.apply(Change::AutoFailover { enabled: true }, None)
            .unwrap();
        core.apply(Change::Lightweight { enabled: true }, None)
            .unwrap();
        assert!(core.apply(Change::Recover, None).is_err());
        assert_eq!(core.engine.as_ref().unwrap().child.id(), pid);
        let view = core.view(false);
        assert_eq!(view["history"].as_array().unwrap().len(), 1);
        assert_eq!(view["history"][0][1], view["stats"]["rx"]);
        assert_eq!(view["history"][0][2], view["stats"]["tx"]);
        core.detach();
        assert!(core.history.is_empty());
        drop(core);
        let core = Core::open(dir.path().into()).unwrap();
        assert!(core.data.auto_failover && core.data.lightweight);
    }
    #[test]
    fn import_from_local_subscription_and_test_while_off() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = Some(format!("http://{}/", listener.local_addr().unwrap()));
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 2048];
            let _ = stream.read(&mut request).unwrap();
            let body = format!("vless://{}@127.0.0.1:1#Local", uuid::Uuid::new_v4());
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let state = Arc::new(Mutex::new(Core::open(dir.clone()).unwrap()));
        assert_eq!(
            change(
                &state,
                Change::Import {
                    group: Group::Default,
                    url
                }
            )
            .unwrap(),
            1
        );
        server.join().unwrap();
        let id = state.lock().unwrap().data.nodes[0].id.clone();
        test_nodes(&state, vec![id]).unwrap();
        assert_eq!(state.lock().unwrap().mode(), Mode::Off);
        assert_eq!(state.lock().unwrap().data.nodes[0].ping, Some(-1));
        drop(state);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn storage_rules_and_redacted_view() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        {
            let mut c = Core::open(dir.clone()).unwrap();
            c.data = crate::model::fixture();
            let id = c.data.rules[1].id.clone();
            c.apply(Change::DeleteRule { id }, None).unwrap();
            let stored = fs::read(dir.join("profiles.dat")).unwrap();
            assert!(!stored.windows(8).any(|w| w == b"password"));
            assert!(!c.view(false).to_string().contains("password"));
            assert!(Core::open(dir.clone()).is_err());
        }
        let c = Core::open(dir.clone()).unwrap();
        assert_eq!(c.data.rules.len(), 2);
        assert_eq!(c.data.nodes.len(), 2);
        drop(c);
        fs::remove_dir_all(dir).unwrap();
    }
}
