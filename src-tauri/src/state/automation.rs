use super::{Core, Shared};
use crate::{
    model::{Result, err},
    network, routing,
};
use std::thread;

impl Core {
    fn set_link(&mut self, link: Option<network::Link>) -> Result<bool> {
        if self.closed || (self.link == link && !(link.is_none() && self.data.sharing.is_some())) {
            return Ok(false);
        }
        let mut next = self.data.clone();
        let changed_name = self.link.as_ref().map(|l| &l.name) != link.as_ref().map(|l| &l.name);
        let profile = link
            .as_ref()
            .and_then(|l| next.networks.get(&l.name))
            .copied();
        let expired = next
            .sharing
            .as_ref()
            .is_some_and(|share| !link.as_ref().is_some_and(|l| l.matches(share)));
        self.link = link;
        if expired {
            next.sharing = None;
            self.log
                .push("Раздача прокси отключена при смене сети".into());
        }
        if changed_name && let Some(profile) = profile {
            next.switch_profile(profile);
        }
        if expired || next.profiles.active != self.data.profiles.active {
            if let Err(e) = self.commit_data(next, true) {
                if expired {
                    // Never restore a listener after losing its network binding.
                    self.disconnect()?;
                    self.data.sharing = None;
                    self.save()?;
                }
                self.link = None;
                return Err(e);
            }
            return Ok(true);
        }
        Ok(false)
    }
}

pub fn observe_network(shared: &Shared) -> Result<bool> {
    let link = network::current()?;
    shared.lock().map_err(err)?.set_link(link)
}

pub fn find_site(shared: &Shared, input: &str, background: bool) -> Result<()> {
    probe_site(shared, input, background, crate::engine::Api::test_url)
}

fn probe_site(
    shared: &Shared,
    input: &str,
    background: bool,
    probe: impl Fn(&crate::engine::Api, &str, &str) -> Result<i64> + Sync,
) -> Result<()> {
    let domain = routing::domain(input.trim())?;
    if !domain.contains('.') || domain.ends_with(".local") || domain.ends_with(".localhost") {
        return Err("Укажите полное доменное имя сайта".into());
    }
    let (api, profile, old, mut ids) = {
        let core = shared.lock().map_err(err)?;
        let engine = core
            .engine
            .as_ref()
            .ok_or("Для AutoRoute включите Proxy или TUN")?;
        let old = core.data.policy.sites.get(&domain).cloned();
        if background && old.is_none() {
            return Ok(());
        }
        let ids = core
            .data
            .nodes
            .iter()
            .map(|n| n.id.clone())
            .collect::<Vec<_>>();
        (engine.api.clone(), core.data.profiles.active, old, ids)
    };
    let url = format!("https://{domain}/");
    if background && let Some(id) = &old {
        if probe(&api, id, &url).is_ok() {
            return Ok(());
        }
        ids.retain(|other| other != id);
    }
    // Bound parallelism and stop at the first working group of servers.
    for chunk in ids.chunks(6) {
        let winner = thread::scope(|scope| {
            let (api, url, probe) = (&api, &url, &probe);
            let jobs: Vec<_> = chunk
                .iter()
                .map(|id| scope.spawn(move || probe(api, id, url).ok().map(|delay| (delay, id))))
                .collect();
            jobs.into_iter()
                .filter_map(|job| job.join().ok().flatten())
                .min()
        });
        let mut core = shared.lock().map_err(err)?;
        if core.closed
            || core.data.profiles.active != profile
            || core
                .engine
                .as_ref()
                .is_none_or(|e| !e.api.same_session(&api))
            || core.data.policy.sites.get(&domain) != old.as_ref()
        {
            return Err("Профиль, правило или подключение изменились".into());
        }
        if let Some((_, id)) = winner {
            let mut next = core.data.clone();
            next.policy.sites.insert(domain, id.clone());
            core.error = None;
            return core.commit_live(next);
        }
    }
    Err(format!("AutoRoute · нет доступного маршрута для {domain}"))
}

pub fn refresh_sites(shared: &Shared) {
    let sites = {
        let core = shared.lock().unwrap();
        if core.closed || core.engine.is_none() {
            return;
        }
        core.data.policy.sites.keys().cloned().collect::<Vec<_>>()
    };
    for site in sites {
        if let Err(e) = find_site(shared, &site, true) {
            shared.lock().unwrap().log.push(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Engine,
        model::{Mode, fixture},
        preferences::Profile,
        state::Change,
    };
    use std::sync::{Arc, Mutex};

    #[test]
    fn automatic_site_retries_and_persists_per_profile() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path().into()).unwrap();
        core.data = fixture();
        let first = core.data.nodes[0].id.clone();
        let second = core.data.nodes[1].id.clone();
        core.engine = Some(Engine::launch(dir.path(), &core.data, Mode::Proxy, &core.log).unwrap());
        let shared = Arc::new(Mutex::new(core));
        probe_site(&shared, "TEST.invalid", false, |_, id, url| {
            assert_eq!(url, "https://test.invalid/");
            Ok(if *id == first { 10 } else { 40 })
        })
        .unwrap();
        assert_eq!(
            shared.lock().unwrap().data.policy.sites["test.invalid"],
            first
        );
        probe_site(&shared, "test.invalid", true, |_, id, _| {
            if *id == first {
                Err("offline".into())
            } else {
                Ok(20)
            }
        })
        .unwrap();
        assert!(
            probe_site(&shared, "test.invalid", false, |_, _, _| Err(
                "offline".into()
            ))
            .is_err()
        );
        drop(shared);
        let mut core = Core::open(dir.path().into()).unwrap();
        assert_eq!(core.data.policy.sites["test.invalid"], second);
        core.data.switch_profile(Profile::Work);
        assert!(core.data.policy.sites.is_empty());
        core.data.switch_profile(Profile::Default);
        core.apply(Change::Remove { id: second }, None).unwrap();
        assert!(core.data.policy.sites.is_empty());
    }

    #[test]
    fn link_transitions_keep_off_and_revoke_sharing() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path().into()).unwrap();
        core.data = fixture();
        let link = |name: &str| {
            Some(network::Link {
                name: name.into(),
                address: Some("192.168.10.7".parse().unwrap()),
                prefix: Some(24),
            })
        };
        core.set_link(link("Wi-Fi · Home")).unwrap();
        core.apply(
            Change::Network {
                name: "Wi-Fi · Home".into(),
                profile: Some(Profile::Games),
            },
            None,
        )
        .unwrap();
        core.data
            .networks
            .insert("Ethernet · LAN".into(), Profile::Work);
        let password = uuid::Uuid::new_v4().to_string();
        core.apply(
            Change::Sharing {
                settings: Some(network::Sharing {
                    network: "Wi-Fi · Home".into(),
                    address: "192.168.10.7".parse().unwrap(),
                    prefix: 24,
                    port: 1080,
                    username: "user".into(),
                    password: password.clone(),
                }),
            },
            None,
        )
        .unwrap();
        assert!(!core.view(true).to_string().contains(&password));
        assert!(core.set_link(link("Ethernet · LAN")).unwrap());
        assert!(core.data.sharing.is_none());
        assert!(core.data.profiles.active == Profile::Work);
        core.set_link(link("Wi-Fi · Home")).unwrap();
        assert!(core.data.profiles.active == Profile::Games);
        assert_eq!(core.mode(), Mode::Off);
    }
}
