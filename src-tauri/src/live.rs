//! Local sing-box source rule sets are watched by the running sidecar.
//! The outbound graph stays fixed. Only the predicates change at runtime.
use crate::model::{Action, Data, Result, err};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

pub type Sets = BTreeMap<String, Value>;

fn bucket(
    sets: &mut Sets,
    rules: &mut Vec<Value>,
    tag: String,
    target: &str,
    predicates: Vec<Value>,
) {
    let mut rule = json!({"rule_set":tag,"action":"reject"});
    if target != "block" {
        rule["action"] = json!("route");
        rule["outbound"] = json!(target);
    }
    rules.push(rule);
    sets.insert(tag, json!({"version":3,"rules":predicates}));
}

pub fn compile(data: &Data, tun: bool) -> Result<(Sets, Vec<Value>)> {
    let mut sets = Sets::new();
    let mut rules = vec![];
    let actions = ["block", "proxy", "direct"];
    let nodes = || data.nodes.iter().map(|n| n.id.as_str());
    // Paths always win over a matching filename, independent of action.
    let mut apps: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    let mut paths = vec![];
    for r in &data.rules {
        let target = match r.action {
            Action::Direct => "direct",
            Action::Block => "block",
            Action::Proxy => r.node.as_deref().unwrap_or("proxy"),
        };
        let predicate = if Path::new(&r.target).is_absolute() {
            paths.push(&r.target);
            json!({"process_path":[r.target]})
        } else {
            let name = json!({"process_name":[r.target]});
            if paths.is_empty() {
                name
            } else {
                json!({"type":"logical","mode":"and","rules":[name,{"process_path":paths,"invert":true}]})
            }
        };
        apps.entry(target).or_default().push(predicate);
    }
    for target in actions.into_iter().chain(nodes()) {
        bucket(
            &mut sets,
            &mut rules,
            format!("app-{target}"),
            target,
            apps.remove(target).unwrap_or_default(),
        );
    }
    if !apps.is_empty() {
        return Err("Узел правила недоступен".into());
    }
    if tun {
        rules.push(json!({"action":"sniff","sniffer":["http","tls","quic"],"timeout":"300ms"}));
    }
    // Group by action without changing first-match semantics. Only a bucket
    // evaluated earlier than its predecessors needs to exclude them.
    let mut ordered = vec![];
    for mut rule in crate::routing::compiled(&data.routes)? {
        let fields = rule.as_object_mut().unwrap();
        fields.remove("action");
        let target = fields.remove("outbound").unwrap_or(json!("block"));
        let rank = actions.iter().position(|a| target == *a).unwrap();
        ordered.push((rank, rule));
    }
    for (rank, target) in actions.iter().enumerate() {
        let mut predicates = vec![];
        let mut prior = vec![];
        for (index, p) in &ordered {
            if *index > rank {
                prior.push(p);
            }
            if *index == rank {
                let predicate = if prior.is_empty() {
                    p.clone()
                } else {
                    json!({"type":"logical","mode":"and","rules":[p,{"type":"logical","mode":"or","rules":prior,"invert":true}]})
                };
                predicates.push(predicate);
            }
        }
        bucket(
            &mut sets,
            &mut rules,
            format!("route-{target}"),
            target,
            predicates,
        );
    }
    for id in nodes() {
        let sites = data
            .policy
            .sites
            .iter()
            .filter(|(_, node)| node.as_str() == id)
            .map(|(domain, _)| json!({"domain":[domain]}))
            .collect();
        bucket(&mut sets, &mut rules, format!("site-{id}"), id, sites);
    }
    Ok((sets, rules))
}

pub fn write(dir: &Path, sets: &Sets) -> Result<Vec<Value>> {
    sets.iter()
        .map(|(tag, content)| {
            let path = dir.join(format!("{tag}.json"));
            fs::write(&path, serde_json::to_vec(content).map_err(err)?).map_err(err)?;
            Ok(json!({"tag":tag,"type":"local","format":"source","path":path}))
        })
        .collect()
}

pub fn publish(dir: &Path, candidate: &Path, sets: &Sets) -> Result<()> {
    // Stage all files first. Keep backups for rollback if an atomic rename fails.
    let mut changed = Vec::new();
    for tag in sets.keys() {
        let name = format!("{tag}.json");
        let dest = dir.join(&name);
        let src = candidate.join(&name);
        if fs::read(&dest).map_err(err)? != fs::read(&src).map_err(err)? {
            let backup = src.with_extension("old");
            fs::copy(&dest, &backup).map_err(err)?;
            changed.push((src, dest, backup));
        }
    }
    for (i, (src, dest, _)) in changed.iter().enumerate() {
        if let Err(e) = crate::windows::replace(src, dest) {
            for (_, dest, old) in changed[..i].iter().rev() {
                crate::windows::replace(old, dest)?;
            }
            return Err(e);
        }
    }
    Ok(())
}

// Assign each source port to exactly one outbound. Hashing avoids aliasing
// with applications that allocate only even ports or consume ports in pairs.
pub fn balance(pool: &[String], rules: &mut Vec<Value>) {
    if pool.len() < 2 {
        return;
    }
    let mut ports = vec![Vec::new(); pool.len()];
    for port in 1..=u16::MAX {
        let hash = u32::from(port).wrapping_mul(0x9e3779b9);
        ports[((u64::from(hash) * pool.len() as u64) >> 32) as usize].push(port);
    }
    for (id, ports) in pool.iter().zip(ports) {
        rules.push(json!({"source_port":ports,"action":"route","outbound":id}));
    }
}
