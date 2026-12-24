use super::{Core, Shared};
use crate::engine::Api;
use crate::model::{Data, Result, err};
use std::thread;

#[derive(Default)]
pub(super) struct Health {
    generation: u64,
    failures: u8,
    cursor: usize,
    pub message: Option<String>,
}

impl Health {
    pub fn reset(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
    }

    fn failed(&mut self) -> bool {
        self.failures = self.failures.saturating_add(1);
        self.failures >= 2
    }

    fn candidates(&mut self, data: &Data, active: &str) -> Vec<String> {
        let Some(node) = data.nodes.iter().find(|n| n.id == active) else {
            return vec![];
        };
        let mut ids: Vec<_> = data
            .nodes
            .iter()
            .filter(|n| n.id != active && n.group == node.group)
            .map(|n| n.id.clone())
            .collect();
        if !ids.is_empty() {
            let len = ids.len();
            ids.rotate_left(self.cursor % len);
            ids.truncate(4);
            self.cursor = (self.cursor + ids.len()) % len;
        }
        ids
    }
}

impl Core {
    pub fn log_failover_error(&self, error: String) {
        self.log.push(format!("Auto Failover — {error}"))
    }

    fn record_ping(&mut self, id: &str, ping: i64) {
        if let Some(node) = self.data.nodes.iter_mut().find(|n| n.id == id) {
            node.ping = Some(ping);
            self.dirty = true;
        }
    }
}

// Only one health worker runs. Never hold the application lock during URL tests.
pub fn check_health(shared: &Shared) -> Result<bool> {
    probe_round(shared, Api::test)
}

fn probe_round(shared: &Shared, probe: impl Fn(&Api, &str) -> Result<i64> + Sync) -> Result<bool> {
    let (api, active, generation) = {
        let core = shared.lock().map_err(err)?;
        let (Some(engine), Some(active)) = (&core.engine, &core.data.selected) else {
            return Ok(false);
        };
        if !core.data.auto_failover || core.closed {
            return Ok(false);
        }
        (engine.api.clone(), active.clone(), core.health.generation)
    };
    let ping = probe(&api, &active).unwrap_or(-1);
    let candidates = {
        let mut core = shared.lock().map_err(err)?;
        if core.health.generation != generation {
            return Ok(false);
        }
        core.record_ping(&active, ping);
        if ping >= 0 {
            if core.health.message.is_some() {
                core.health.reset()
            }
            return Ok(false);
        }
        if !core.health.failed() {
            core.health.message = Some("Узел не ответил. Повторим проверку".into());
            return Ok(false);
        }
        core.health.message = Some("Проверяем резервные узлы…".into());
        let Core { data, health, .. } = &mut *core;
        health.candidates(data, &active)
    };
    let results = thread::scope(|scope| {
        let api = &api;
        let probe = &probe;
        let jobs: Vec<_> = candidates
            .iter()
            .map(|id| scope.spawn(move || (id, probe(api, id).unwrap_or(-1))))
            .collect();
        jobs.into_iter()
            .map(|job| job.join().unwrap())
            .collect::<Vec<_>>()
    });
    let mut core = shared.lock().map_err(err)?;
    // Off, a manual selection, a new engine or a settings change supersedes this round.
    if core.health.generation != generation {
        return Ok(false);
    }
    for (id, delay) in &results {
        core.record_ping(id, *delay)
    }
    let Some((id, _)) = results
        .into_iter()
        .filter(|(_, ms)| *ms >= 0)
        .min_by_key(|(_, ms)| *ms)
    else {
        core.health.message = Some("В группе нет доступной замены. Проверки продолжаются".into());
        return Ok(false);
    };
    if let Err(e) = api.select(id) {
        core.health.message = Some("Не удалось переключить узел. Проверки продолжаются".into());
        return Err(e);
    }
    core.data.selected = Some(id.clone());
    core.health.reset();
    core.health.message = Some("Подключён резервный узел".into());
    core.log.push(format!("Auto Failover — {active} → {id}"));
    core.dirty = true;
    if let Err(e) = core.save() {
        core.report(e)
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Engine, model::Mode, state::Change};
    use std::sync::{Arc, Mutex};

    #[test]
    fn switches_after_two_failures_and_ignores_disabled_round() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path().into()).unwrap();
        core.data = crate::model::fixture();
        core.data.auto_failover = true;
        let original = core.data.selected.clone();
        let backup = Some(core.data.nodes[1].id.clone());
        // Exercise the real selector and profile store. Supply deterministic
        // probe results so this test never contacts a public URL-test service.
        core.engine = Some(Engine::launch(dir.path(), &core.data, Mode::Proxy, &core.log).unwrap());
        let shared = Arc::new(Mutex::new(core));
        let probe = |_: &Api, id: &str| {
            if Some(id) == backup.as_deref() {
                Ok(12)
            } else {
                Err("offline".into())
            }
        };
        assert!(!probe_round(&shared, probe).unwrap());
        assert!(
            !probe_round(&shared, |api, id| {
                if Some(id) == backup.as_deref() {
                    shared
                        .lock()
                        .unwrap()
                        .apply(Change::AutoFailover { enabled: false }, None)
                        .unwrap();
                }
                probe(api, id)
            })
            .unwrap()
        );
        {
            let mut core = shared.lock().unwrap();
            assert!(!core.data.auto_failover);
            assert_eq!(core.data.selected, original);
            assert_eq!(core.data.nodes[1].ping, None);
            core.apply(Change::AutoFailover { enabled: true }, None)
                .unwrap();
        }
        assert!(!probe_round(&shared, probe).unwrap());
        assert!(!probe_round(&shared, |_, _| Ok(8)).unwrap());
        assert!(!probe_round(&shared, probe).unwrap());
        assert_eq!(shared.lock().unwrap().data.selected, original);
        assert!(probe_round(&shared, probe).unwrap());
        assert_eq!(shared.lock().unwrap().data.selected, backup);
        drop(shared);
        assert_eq!(Core::open(dir.path().into()).unwrap().data.selected, backup);
    }

    #[test]
    fn rotates_within_group_and_invalidates_old_probes() {
        let mut data = crate::model::fixture();
        let active = data.selected.clone().unwrap();
        data.nodes[1].group = crate::model::Group::Default;
        let mut health = Health::default();
        assert!(health.candidates(&data, &active).is_empty());
        for i in 0..6 {
            let mut n = data.nodes[0].clone();
            n.id = i.to_string();
            data.nodes.push(n);
        }
        assert!(!health.failed());
        assert!(health.failed());
        assert_eq!(health.candidates(&data, &active), ["0", "1", "2", "3"]);
        assert_eq!(health.candidates(&data, &active), ["4", "5", "0", "1"]);
        let generation = health.generation;
        health.reset();
        assert_ne!(generation, health.generation);
        assert!(!health.failed());
    }
}
