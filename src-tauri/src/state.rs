use crate::{
    engine::{Engine, Log},
    model::{Data, Group, Mode, Result, Rule, err, import_source},
    windows,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

pub type Shared = Arc<Mutex<Core>>;
pub struct Core {
    pub data: Data,
    dir: PathBuf,
    _lock: File,
    engine: Option<Engine>,
    log: Log,
    stats: Value,
    error: Option<String>,
    saved: Instant,
    dirty: bool,
    closed: bool,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    Mode { mode: Mode },
    Select { id: String },
    Remove { id: String },
    SaveRule { rule: Rule },
    DeleteRule { id: String },
    Import { group: Group, url: Option<String> },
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
        let _ = fs::remove_file(dir.join("config.json"));
        let _ = fs::remove_file(dir.join("rustbox-update.exe"));
        Ok(Self {
            data,
            dir,
            _lock: lock,
            engine: None,
            log: Log::default(),
            stats: Value::Null,
            error: None,
            saved: Instant::now(),
            dirty: false,
            closed: false,
        })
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
                    "id":n.id,"ping":n.ping,"traffic":n.traffic
                })
            })
            .collect();
        json!({"version":env!("CARGO_PKG_VERSION"),"nodes":nodes,"mode":self.mode(),"selected":self.data.selected,"rules":self.data.rules,
            "logs":if logs{self.log.lines()}else{vec![]},"stats":self.stats,"error":self.error})
    }

    fn stop(&mut self) -> Result<()> {
        self.engine.take();
        self.stats = Value::Null;
        windows::set_proxy(None)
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
        if self.engine.is_some() {
            self.stop()?
        }
        let engine = Engine::launch(&self.dir, &self.data, mode, &self.log)?;
        if mode == Mode::Proxy {
            windows::set_proxy(Some(engine.config.mixed)).inspect_err(|_| {
                let _ = windows::set_proxy(None);
            })?;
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
        match change {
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
        let mode = self.mode();
        let prev = std::mem::replace(&mut self.data, next);
        if let Err(e) = self.save() {
            self.data = prev;
            return Err(e);
        }
        if mode != Mode::Off {
            let target = if self.data.nodes.is_empty() {
                Mode::Off
            } else {
                mode
            };
            if let Err(e) = self.connect(target) {
                self.data = prev;
                self.save()?;
                return Err(e);
            }
        }
        Ok(count)
    }
    pub fn tick(&mut self) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        match engine.child.try_wait() {
            Ok(None) => match engine.sample() {
                Ok((stats, bytes)) => {
                    self.stats = stats;
                    if let Some(n) = self
                        .data
                        .nodes
                        .iter_mut()
                        .find(|n| Some(&n.id) == self.data.selected.as_ref())
                    {
                        n.traffic = n.traffic.saturating_add(bytes);
                        self.dirty |= bytes > 0;
                    }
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
                let e = self
                    .stop()
                    .err()
                    .unwrap_or_else(|| format!("sing-box остановлен. {status:?}"));
                self.report(e)
            }
        }
    }
}

pub fn change(shared: &Shared, change: Change) -> Result<usize> {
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
            let e = Engine::launch(&dir, &core.data, Mode::Proxy, &core.log).inspect_err(|_| {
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
