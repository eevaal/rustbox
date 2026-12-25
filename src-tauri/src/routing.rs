use crate::model::{Action, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::IpAddr;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Destination {
    Any,
    Domain,
    Suffix,
    Cidr,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Network {
    Any,
    Tcp,
    Udp,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct RouteRule {
    id: String,
    enabled: bool,
    kind: Destination,
    value: String,
    network: Network,
    ports: String,
    action: Action,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum RouteChange {
    Save { rule: RouteRule },
    Enable { id: String, enabled: bool },
    Move { id: String, up: bool },
    Delete { id: String },
}

pub fn proxy_domain(domain: &str) -> RouteRule {
    RouteRule {
        id: String::new(),
        enabled: true,
        kind: Destination::Domain,
        value: domain.into(),
        network: Network::Any,
        ports: String::new(),
        action: Action::Proxy,
    }
}

fn domain(input: &str) -> Result<String> {
    let invalid = "Введите домен без протокола, пути или порта";
    if input.contains('%') || input.chars().any(char::is_whitespace) {
        return Err(invalid.into());
    }
    let Ok(url::Host::Domain(name)) = url::Host::parse(input.trim_end_matches('.')) else {
        return Err(invalid.into());
    };
    if name.len() > 253
        || name.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err(invalid.into());
    }
    Ok(name)
}

fn cidr(input: &str) -> Result<String> {
    let (address, prefix) = input
        .split_once('/')
        .map_or((input, None), |(a, p)| (a, Some(p)));
    let ip = address
        .parse::<IpAddr>()
        .map_err(|_| "Укажите адрес IPv4 или IPv6")?;
    let bits = if ip.is_ipv4() { 32 } else { 128 };
    let prefix = prefix
        .map_or(Ok(bits), str::parse::<u8>)
        .map_err(|_| "Неверная маска CIDR")?;
    if prefix > bits {
        return Err(format!(
            "Для этого адреса длина префикса должна быть от 0 до {bits}"
        ));
    }
    let aligned = match ip {
        IpAddr::V4(addr) => addr.to_bits().trailing_zeros(),
        IpAddr::V6(addr) => addr.to_bits().trailing_zeros(),
    };
    if aligned < u32::from(bits - prefix) {
        return Err("Для CIDR укажите начало сети, например 192.168.1.0/24".into());
    }
    Ok(format!("{ip}/{prefix}"))
}

fn ports(input: &str) -> Result<(Vec<u16>, Vec<String>)> {
    let mut numbers = vec![];
    let mut ranges = vec![];
    if !input.trim().is_empty() {
        let parse = |s: &str| {
            s.trim()
                .parse::<u16>()
                .ok()
                .filter(|n| *n != 0)
                .ok_or("Укажите порты от 1 до 65535 через запятую или диапазон через дефис")
        };
        for item in input.split(',') {
            if let Some((from, to)) = item.split_once('-') {
                let (from, to) = (parse(from)?, parse(to)?);
                if from >= to {
                    return Err("Начальный порт должен быть меньше конечного".into());
                }
                ranges.push(format!("{from}:{to}"));
            } else {
                numbers.push(parse(item)?);
            }
        }
    }
    Ok((numbers, ranges))
}

impl RouteRule {
    fn normalize(&mut self) -> Result<()> {
        self.ports = self.ports.trim().into();
        ports(&self.ports)?;
        let input = self.value.trim();
        self.value = match self.kind {
            Destination::Any if self.network == Network::Any && self.ports.is_empty() => {
                return Err("Выберите протокол или укажите порты для правила без адреса".into());
            }
            Destination::Any => String::new(),
            Destination::Domain => domain(input)?,
            Destination::Suffix => domain(
                input
                    .strip_prefix("*.")
                    .unwrap_or(input)
                    .trim_start_matches('.'),
            )?,
            Destination::Cidr => cidr(input)?,
        };
        Ok(())
    }

    fn compile(&self) -> Result<Value> {
        let mut rule = match self.action {
            Action::Block => json!({"action":"reject"}),
            action => json!({"action":"route","outbound":action}),
        };
        match self.kind {
            Destination::Any => {}
            Destination::Domain => rule["domain"] = json!([self.value]),
            Destination::Suffix => rule["domain_suffix"] = json!([self.value]),
            Destination::Cidr => rule["ip_cidr"] = json!([self.value]),
        }
        if self.network != Network::Any {
            rule["network"] = json!(self.network);
        }
        let (numbers, ranges) = ports(&self.ports)?;
        if !numbers.is_empty() {
            rule["port"] = json!(numbers)
        }
        if !ranges.is_empty() {
            rule["port_range"] = json!(ranges)
        }
        Ok(rule)
    }
}

pub fn append_rules(routes: &[RouteRule], rules: &mut Vec<Value>, tun: bool) -> Result<bool> {
    // TUN initially sees IP addresses. Match hostnames from DNS replies and
    // protocol metadata without overriding the destination of the connection.
    let domains = tun
        && routes
            .iter()
            .any(|r| r.enabled && matches!(r.kind, Destination::Domain | Destination::Suffix));
    if domains {
        rules.push(json!({"action":"sniff","sniffer":["http","tls","quic"],"timeout":"300ms"}));
    }
    for rule in routes.iter().filter(|r| r.enabled) {
        rules.push(rule.compile()?);
    }
    Ok(domains)
}

pub fn apply(routes: &mut Vec<RouteRule>, action: RouteChange) -> Result<()> {
    let index = |id: &str| {
        routes
            .iter()
            .position(|r| r.id == id)
            .ok_or("Правило не найдено")
    };
    match action {
        RouteChange::Save { mut rule } => {
            rule.normalize()?;
            if rule.id.is_empty() {
                rule.id = Uuid::new_v4().to_string();
                routes.push(rule);
            } else {
                let i = index(&rule.id)?;
                routes[i] = rule;
            }
        }
        RouteChange::Enable { id, enabled } => {
            let i = index(&id)?;
            routes[i].enabled = enabled;
        }
        RouteChange::Move { id, up } => {
            let i = index(&id)?;
            let other = i
                .checked_add_signed(if up { -1 } else { 1 })
                .filter(|j| *j < routes.len())
                .ok_or("Правило уже у края списка")?;
            routes.swap(i, other);
        }
        RouteChange::Delete { id } => {
            let i = index(&id)?;
            routes.remove(i);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        model::{Mode, fixture},
    };

    #[test]
    fn validates_destinations_and_ports() {
        assert_eq!(domain("EXAMPLE.ORG.").unwrap(), "example.org");
        assert_eq!(domain("пример.рф").unwrap(), "xn--e1afmkfd.xn--p1ai");
        for invalid in [
            "",
            "*.org",
            "https://example.org",
            "foo..org",
            "-a.test",
            "foo:80",
            "192.0.2.1",
        ] {
            assert!(domain(invalid).is_err(), "{invalid}");
        }
        assert_eq!(cidr("::1").unwrap(), "::1/128");
        assert_eq!(cidr("192.0.2.1").unwrap(), "192.0.2.1/32");
        assert_eq!(cidr("::/0").unwrap(), "::/0");
        for invalid in ["::/129", "192.0.2.0/33", "192.0.2.1/24", "localhost"] {
            assert!(cidr(invalid).is_err(), "{invalid}");
        }
        for invalid in ["0", "65536", "80-", "80, ", "9-8", "udp"] {
            assert!(ports(invalid).is_err(), "{invalid}");
        }
        let mut routes = vec![];
        let mut rule = proxy_domain("");
        rule.kind = Destination::Any;
        assert!(apply(&mut routes, RouteChange::Save { rule }).is_err());
        assert!(routes.is_empty());
    }

    #[test]
    fn block_rule_precedes_private_bypass_in_live_proxy() {
        use crate::engine::{Engine, Log};
        use std::{io::ErrorKind, net::TcpListener, time::Duration};

        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let address = server.local_addr().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut data = fixture();
        let rule = RouteRule {
            kind: Destination::Cidr,
            network: Network::Tcp,
            ports: address.port().to_string(),
            action: Action::Block,
            ..proxy_domain("127.0.0.1")
        };
        apply(&mut data.routes, RouteChange::Save { rule }).unwrap();
        let request = |data: &crate::model::Data| {
            let engine = Engine::launch(dir.path(), data, Mode::Proxy, &Log::default()).unwrap();
            let client = reqwest::blocking::Client::builder()
                .proxy(
                    reqwest::Proxy::all(format!("http://127.0.0.1:{}", engine.config.mixed))
                        .unwrap(),
                )
                .timeout(Duration::from_secs(2))
                .build()
                .unwrap();
            // A rejected request must never reach the local listener, even if
            // the mixed inbound has already acknowledged the client.
            std::thread::scope(|scope| {
                let request = scope.spawn(|| client.get(format!("http://{address}/")).send());
                loop {
                    match server.accept() {
                        Err(e) if e.kind() == ErrorKind::WouldBlock && !request.is_finished() => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Ok((socket, _)) => {
                            drop(socket);
                            return Ok(());
                        }
                        Err(e) => return Err(e),
                    }
                }
            })
        };
        assert_eq!(request(&data).unwrap_err().kind(), ErrorKind::WouldBlock);
        let id = data.routes[0].id.clone();
        apply(&mut data.routes, RouteChange::Enable { id, enabled: false }).unwrap();
        assert!(request(&data).is_ok());
    }

    #[test]
    fn ordered_rules_work_in_both_modes() {
        let dir = tempfile::tempdir().unwrap();
        let mut data = fixture();
        for (kind, value, network, ports, action) in [
            (
                Destination::Suffix,
                "*.example.org",
                Network::Tcp,
                "80,443,8000-8100",
                Action::Block,
            ),
            (
                Destination::Domain,
                "www.example.org",
                Network::Any,
                "",
                Action::Direct,
            ),
            (
                Destination::Cidr,
                "2001:db8::/32",
                Network::Udp,
                "53",
                Action::Proxy,
            ),
            (Destination::Any, "", Network::Udp, "123", Action::Direct),
            (
                Destination::Domain,
                "disabled.example.org",
                Network::Any,
                "",
                Action::Block,
            ),
        ] {
            let rule = RouteRule {
                kind,
                network,
                ports: ports.to_owned(),
                action,
                ..proxy_domain(value)
            };
            apply(&mut data.routes, RouteChange::Save { rule }).unwrap();
        }
        let id = data.routes[1].id.clone();
        apply(
            &mut data.routes,
            RouteChange::Move {
                id: id.clone(),
                up: true,
            },
        )
        .unwrap();
        assert!(apply(&mut data.routes, RouteChange::Move { id, up: true }).is_err());
        let id = data.routes[4].id.clone();
        apply(
            &mut data.routes,
            RouteChange::Enable {
                id: id.clone(),
                enabled: false,
            },
        )
        .unwrap();
        for mode in [Mode::Proxy, Mode::TUN] {
            let config = Config::checked(dir.path(), &data, mode).unwrap();
            let v: Value = serde_json::from_slice(&std::fs::read(&config.path).unwrap()).unwrap();
            let rules = &v["route"]["rules"];
            let mut start = data.rules.len();
            if mode == Mode::TUN {
                assert_eq!(v["dns"]["reverse_mapping"], true);
                assert_eq!(rules[start]["action"], "sniff");
                start += 1;
            }
            assert_eq!(rules[start]["domain"][0], "www.example.org");
            assert_eq!(rules[start]["outbound"], "direct");
            assert_eq!(rules[start + 1]["domain_suffix"][0], "example.org");
            assert_eq!(rules[start + 1]["action"], "reject");
            assert_eq!(rules[start + 1]["port"], json!([80, 443]));
            assert_eq!(rules[start + 1]["port_range"][0], "8000:8100");
            assert_eq!(rules[start + 2]["ip_cidr"][0], "2001:db8::/32");
            assert_eq!(rules[start + 3]["network"], "udp");
            assert_eq!(rules[start + 3]["port"][0], 123);
            assert!(!rules.to_string().contains("disabled.example.org"));
            assert_eq!(
                rules.as_array().unwrap().last().unwrap()["ip_is_private"],
                true
            );
        }
        let mut edited = data.routes[4].clone();
        edited.value = "edited.example.org".into();
        apply(&mut data.routes, RouteChange::Save { rule: edited }).unwrap();
        assert_eq!(data.routes[4].value, "edited.example.org");
        apply(&mut data.routes, RouteChange::Delete { id }).unwrap();
        assert_eq!(data.routes.len(), 4);
    }
}
