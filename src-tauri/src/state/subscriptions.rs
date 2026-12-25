use super::{Core, Shared};
use crate::model::{Data, Group, Node, Result, err, import_source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};
use url::Url;
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
pub struct Subscription {
    id: String,
    name: String,
    url: String,
    group: Group,
    hours: u32,
    checked: u64,
    updated: u64,
    error: Option<String>,
    revision: u64,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    Save {
        id: Option<String>,
        name: String,
        url: Option<String>,
        group: Group,
        hours: u32,
    },
    Refresh {
        id: String,
    },
    Remove {
        id: String,
        keep: bool,
    },
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Subscription {
    fn next_check(&self) -> Option<u64> {
        let interval = if self.error.is_some() {
            900
        } else {
            u64::from(self.hours) * 3600
        };
        (self.hours > 0).then(|| self.checked.saturating_add(interval))
    }

    fn owns(&self, node: &Node) -> bool {
        node.subscription.as_ref() == Some(&self.id)
    }
}

// Only the encrypted profile store receives subscription URLs.
pub fn view(data: &Data) -> Value {
    Value::Array(
        data.subscriptions
            .iter()
            .map(|s| {
                json!({
                    "id":s.id,"name":s.name,"group":s.group,"hours":s.hours,
                    "updated":s.updated,"next":s.next_check(),"error":s.error,
                    "count":data.nodes.iter().filter(|n| s.owns(n)).count()
                })
            })
            .collect(),
    )
}

fn source<'a>(data: &'a Data, id: &str) -> Result<&'a Subscription> {
    data.subscriptions
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "Подписка не найдена".into())
}

fn replace_source(data: &mut Data, mut sub: Subscription) {
    sub.revision = sub.revision.wrapping_add(1);
    if let Some(old) = data.subscriptions.iter_mut().find(|s| s.id == sub.id) {
        *old = sub;
    } else {
        data.subscriptions.push(sub);
    }
}

fn validate(data: &Data, sub: &mut Subscription) -> Result<()> {
    if sub.name.contains("://") {
        return Err("Введите название, а ссылку вставьте в поле URL".into());
    }
    if sub.name.is_empty()
        || sub.name.chars().count() > 80
        || sub.name.chars().any(char::is_control)
    {
        return Err("Введите название подписки до 80 символов".into());
    }
    if !matches!(sub.hours, 0 | 1 | 6 | 12 | 24 | 72 | 168) {
        return Err("Недопустимый интервал обновления".into());
    }
    let mut address = Url::parse(sub.url.trim()).map_err(|_| "Проверьте URL подписки")?;
    if !matches!(address.scheme(), "http" | "https") || !address.has_host() {
        return Err("Нужна ссылка HTTP или HTTPS".into());
    }
    address.set_fragment(None);
    sub.url = address.into();
    if data
        .subscriptions
        .iter()
        .any(|s| s.id != sub.id && s.url == sub.url)
    {
        return Err("Подписка с таким адресом уже добавлена".into());
    }
    Ok(())
}

fn download(sub: &Subscription) -> Result<Vec<Node>> {
    let body = import_source(Some(sub.url.clone()))?;
    let mut parsed = Data::default();
    parsed.add(&body, sub.group)?;
    Ok(parsed.nodes)
}

// An unchanged outbound keeps its ID, selection, counters and favorites even
// when the provider renames it. Other subscriptions and manual nodes are separate.
fn reconcile(data: &mut Data, sub: &Subscription, mut incoming: Vec<Node>) -> bool {
    let pos = data
        .nodes
        .iter()
        .position(|n| sub.owns(n))
        .unwrap_or(data.nodes.len());
    let mut previous: HashMap<_, _> = data
        .nodes
        .extract_if(.., |n| sub.owns(n))
        .map(|mut n| (n.outbound.take(), n))
        .collect();
    let mut reconnect = previous.len() != incoming.len();
    for node in &mut incoming {
        node.subscription = Some(sub.id.clone());
        if let Some(mut old) = previous.remove(&node.outbound) {
            old.outbound = node.outbound.take();
            if node.name != format!("{} {}", node.protocol, &node.id[..6]) {
                old.name = std::mem::take(&mut node.name);
            }
            old.tags = std::mem::take(&mut node.tags);
            old.group = sub.group;
            *node = old;
        } else {
            reconnect = true;
        }
    }
    if data.selected.is_none()
        || previous
            .values()
            .any(|n| Some(&n.id) == data.selected.as_ref())
    {
        data.selected = incoming
            .first()
            .or(data.nodes.first())
            .map(|n| n.id.clone());
    }
    data.nodes.splice(pos..pos, incoming);
    reconnect
}

fn record_error(core: &mut Core, sub: &Subscription, message: &str) -> Result<()> {
    // Saving a different URL should leave the old subscription untouched on error.
    if let Ok(saved) = source(&core.data, &sub.id)
        && saved.url == sub.url
    {
        let mut failed = saved.clone();
        failed.checked = now();
        failed.error = Some(message.into());
        let mut next = core.data.clone();
        replace_source(&mut next, failed);
        core.commit_data(next, false)?;
    }
    Ok(())
}

fn sync(shared: &Shared, mut sub: Subscription) -> Result<usize> {
    // Neither the HTTP request nor parsing can block snapshots or the engine tick.
    let result = download(&sub);
    let mut core = shared.lock().map_err(err)?;
    let revision = source(&core.data, &sub.id).map_or(0, |s| s.revision);
    if core.closed || revision != sub.revision {
        return Err("Подписка изменилась во время загрузки. Повторите обновление".into());
    }
    validate(&core.data, &mut sub)?;
    let nodes = match result {
        Ok(nodes) => nodes,
        Err(e) => {
            record_error(&mut core, &sub, &e)?;
            return Err(e);
        }
    };
    let count = nodes.len();
    let mut next = core.data.clone();
    let reconnect = reconcile(&mut next, &sub, nodes);
    sub.checked = now();
    sub.updated = sub.checked;
    sub.error = None;
    replace_source(&mut next, sub.clone());
    if let Err(e) = core.commit_data(next, reconnect) {
        record_error(&mut core, &sub, "Не удалось применить конфигурацию.")?;
        return Err(e);
    }
    Ok(count)
}

pub fn change(shared: &Shared, action: Action) -> Result<usize> {
    let mut core = shared.lock().map_err(err)?;
    if core.closed {
        return Err("RustBox закрывается".into());
    }
    match action {
        Action::Refresh { id } => {
            let sub = source(&core.data, &id)?.clone();
            drop(core);
            sync(shared, sub)
        }
        Action::Save {
            id,
            name,
            url,
            group,
            hours,
        } => {
            let prev = id.as_deref().map(|id| source(&core.data, id)).transpose()?;
            let mut sub = Subscription {
                id: id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                name: name.trim().to_owned(),
                group,
                hours,
                url: url
                    .or_else(|| prev.as_ref().map(|s| s.url.clone()))
                    .unwrap_or_default(),
                checked: 0,
                updated: 0,
                error: None,
                revision: prev.map_or(0, |s| s.revision),
            };
            validate(&core.data, &mut sub)?;
            if let Some(mut old) = prev.filter(|s| s.url == sub.url).cloned() {
                let mut next = core.data.clone();
                old.name = sub.name;
                old.hours = hours;
                old.group = group;
                for n in next.nodes.iter_mut().filter(|n| old.owns(n)) {
                    n.group = group;
                }
                replace_source(&mut next, old);
                core.commit_data(next, false)?;
                Ok(0)
            } else {
                drop(core);
                sync(shared, sub)
            }
        }
        Action::Remove { id, keep } => {
            let sub = source(&core.data, &id)?;
            let mut next = core.data.clone();
            next.subscriptions.retain(|s| s.id != id);
            let reconnect = if keep {
                for n in next.nodes.iter_mut().filter(|n| sub.owns(n)) {
                    n.subscription = None;
                }
                false
            } else {
                reconcile(&mut next, sub, Vec::new())
            };
            core.commit_data(next, reconnect)?;
            Ok(0)
        }
    }
}

pub fn refresh_due(shared: &Shared) -> Result<bool> {
    let due: Vec<_> = {
        let core = shared.lock().map_err(err)?;
        core.data
            .subscriptions
            .iter()
            .filter(|s| s.next_check().is_some_and(|t| t <= now()))
            .cloned()
            .collect()
    };
    let mut changed = false;
    for sub in due {
        {
            let core = shared.lock().map_err(err)?;
            if core.closed {
                break;
            }
            if !source(&core.data, &sub.id).is_ok_and(|s| s.revision == sub.revision) {
                continue;
            }
        }
        let name = sub.name.clone();
        match sync(shared, sub) {
            Ok(_) => changed = true,
            Err(e) => shared
                .lock()
                .map_err(err)?
                .log
                .push(format!("Подписка «{name}» — {e}")),
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{Arc, Mutex},
        thread,
    };

    fn save(id: Option<String>, url: Option<String>, hours: u32) -> Action {
        Action::Save {
            id,
            url,
            name: "Local".into(),
            group: Group::VPN,
            hours,
        }
    }

    #[test]
    fn automatic_refresh_preserves_metadata_and_recovers_after_bad_feed() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let secret = Uuid::new_v4().to_string();
        let address = format!("http://{}/?token={secret}", listener.local_addr().unwrap());
        let user = Uuid::new_v4();
        let server = thread::spawn(move || {
            for body in [
                format!("vless://{user}@localhost:443#First"),
                format!("vless://{user}@localhost:443#Renamed\nvless://{user}@localhost:444#Next"),
                String::from("invalid feed"),
                format!("vless://{user}@localhost:444#Next"),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0; 2048];
                assert!(stream.read(&mut buf).unwrap() > 0);
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let shared = Arc::new(Mutex::new(Core::open(dir.path().into()).unwrap()));
        assert_eq!(
            change(&shared, save(None, Some(address.clone()), 24)).unwrap(),
            1
        );
        assert!(change(&shared, save(None, Some(address), 24)).is_err());
        assert!(!refresh_due(&shared).unwrap());
        let (source_id, first) = {
            let mut core = shared.lock().unwrap();
            let data = &mut core.data;
            data.nodes[0].favorite = true;
            data.nodes[0].traffic = 5000;
            data.subscriptions[0].checked = 0;
            (data.subscriptions[0].id.clone(), data.nodes[0].id.clone())
        };
        assert!(refresh_due(&shared).unwrap());
        {
            let mut core = shared.lock().unwrap();
            let data = &mut core.data;
            assert_eq!(data.nodes.len(), 2);
            assert_eq!(data.selected.as_ref(), Some(&first));
            assert_eq!(data.nodes[0].name, "Renamed");
            assert_eq!(data.nodes[0].traffic, 5000);
            assert!(data.nodes[0].favorite);
            data.subscriptions[0].checked = 0;
        }
        assert!(!refresh_due(&shared).unwrap());
        {
            let core = shared.lock().unwrap();
            assert_eq!(core.data.nodes.len(), 2);
            let sub = &core.data.subscriptions[0];
            assert!(sub.error.is_some());
            assert_eq!(sub.next_check(), Some(sub.checked + 900));
            assert!(!core.view(true).to_string().contains(&secret));
        }
        change(&shared, save(Some(source_id.clone()), None, 0)).unwrap();
        assert!(
            shared.lock().unwrap().data.subscriptions[0]
                .next_check()
                .is_none()
        );
        change(
            &shared,
            Action::Refresh {
                id: source_id.clone(),
            },
        )
        .unwrap();
        server.join().unwrap();
        drop(shared);
        let data_file = std::fs::read(dir.path().join("profiles.dat")).unwrap();
        assert!(
            !data_file
                .windows(secret.len())
                .any(|bytes| bytes == secret.as_bytes())
        );
        let core = Core::open(dir.path().into()).unwrap();
        assert!(core.data.subscriptions[0].error.is_none());
        assert_eq!(core.data.nodes.len(), 1);
        assert_eq!(core.data.selected.as_ref(), Some(&core.data.nodes[0].id));
        let state = Arc::new(Mutex::new(core));
        change(
            &state,
            Action::Remove {
                id: source_id,
                keep: true,
            },
        )
        .unwrap();
        let core = state.lock().unwrap();
        assert!(core.data.subscriptions.is_empty());
        assert!(core.data.nodes[0].subscription.is_none());
    }

    #[test]
    fn deleting_a_source_only_removes_its_own_nodes() {
        let mut data = crate::model::fixture();
        let source = Subscription {
            name: "Local".into(),
            id: Uuid::new_v4().to_string(),
            url: String::new(),
            group: Group::VPN,
            hours: 0,
            checked: 0,
            updated: 0,
            error: None,
            revision: 1,
        };
        data.nodes[0].subscription = Some(source.id.clone());
        let other = data.nodes[1].id.clone();
        assert!(reconcile(&mut data, &source, vec![]));
        assert_eq!(data.nodes.len(), 1);
        assert_eq!(data.selected, Some(other));
    }
}
