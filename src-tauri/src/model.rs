use base64::{Engine, engine::general_purpose::*};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Read, path::Path, time::Duration};
use url::Url;
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, String>;
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Debug)]
#[allow(clippy::upper_case_acronyms)] // The wire and tray labels use TUN verbatim.
pub enum Mode {
    #[default]
    Off,
    Proxy,
    TUN,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[allow(clippy::upper_case_acronyms)] // The persisted group name is VPN.
pub enum Group {
    Default,
    VPN,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Node {
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub subscription: Option<String>,
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub group: Group,
    pub tags: Vec<String>,
    pub ping: Option<i64>,
    pub traffic: u64,
    pub outbound: Value,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Direct,
    Proxy,
    Block,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Rule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    pub id: String,
    pub target: String,
    pub action: Action,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Data {
    #[serde(default)]
    pub policy: crate::network::Policy,
    #[serde(default)]
    pub networks: std::collections::BTreeMap<String, crate::preferences::Profile>,
    #[serde(default)]
    pub sharing: Option<crate::network::Sharing>,
    #[serde(default)]
    pub kill_switch: bool,
    #[serde(default)]
    pub profiles: crate::preferences::Profiles,
    #[serde(default)]
    pub theme: crate::preferences::Theme,
    #[serde(default)]
    pub routes: Vec<crate::routing::RouteRule>,
    #[serde(default)]
    pub subscriptions: Vec<crate::state::subscriptions::Subscription>,
    #[serde(default)]
    pub auto_failover: bool,
    #[serde(default)]
    pub lightweight: bool,
    pub nodes: Vec<Node>,
    pub selected: Option<String>,
    pub rules: Vec<Rule>,
}

impl Data {
    pub fn add(&mut self, body: &str, group: Group) -> Result<usize> {
        let content = decode_subscription(body)?;
        let mut added = 0;
        for (i, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if !line.starts_with("vless://")
                && !line.starts_with("hysteria2://")
                && !line.starts_with("hy2://")
            {
                continue;
            }
            let node = parse(line, group).map_err(|e| format!("Строка {}. {e}", i + 1))?;
            if self
                .nodes
                .iter()
                .any(|n| n.group == group && n.outbound == node.outbound)
            {
                continue;
            }
            self.selected.get_or_insert_with(|| node.id.clone());
            self.nodes.push(node);
            added += 1;
        }
        if added == 0 {
            return Err("Нет новых узлов VLESS или Hysteria2 в этой группе".into());
        }
        Ok(added)
    }

    pub fn upsert(&mut self, mut rule: Rule) -> Result<()> {
        if let Some(id) = &rule.node
            && (rule.action != Action::Proxy || !self.nodes.iter().any(|n| &n.id == id))
        {
            return Err("Выберите существующий узел для программы".into());
        }
        rule.target = rule.target.trim().trim_matches('"').to_owned();
        let target = &rule.target;
        if !target.to_ascii_lowercase().ends_with(".exe")
            || target.len() <= 4
            || target.contains(['*', '?', '\n', '\r', '\0', '"', '<', '>', '|'])
            || (target.contains(['/', '\\', ':']) && !Path::new(target).is_absolute())
        {
            return Err("Укажите имя .exe или абсолютный путь к файлу .exe".into());
        }
        let same = self
            .rules
            .iter()
            .find(|r| r.target.eq_ignore_ascii_case(target));
        if rule.id.is_empty() {
            rule.id = same
                .map(|r| r.id.clone())
                .unwrap_or_else(|| Uuid::new_v4().to_string());
        } else if same.is_some_and(|r| r.id != rule.id) {
            return Err("Для этой программы уже есть правило".into());
        } else if !self.rules.iter().any(|r| r.id == rule.id) {
            return Err("Правило не найдено".into());
        }
        if let Some(prev) = self.rules.iter_mut().find(|r| r.id == rule.id) {
            *prev = rule
        } else {
            self.rules.push(rule)
        }
        self.rules
            .sort_by_key(|r| !Path::new(&r.target).is_absolute());
        Ok(())
    }
}

fn decoded(s: &str) -> Result<String> {
    percent_decode_str(s)
        .decode_utf8()
        .map(|s| s.into_owned())
        .map_err(|_| "Некорректный UTF-8".into())
}

fn parse(line: &str, group: Group) -> Result<Node> {
    let u = Url::parse(line).map_err(|_| "Некорректная ссылка")?;
    let host = u
        .host_str()
        .ok_or("Нет адреса сервера")?
        .trim_matches(['[', ']']);
    let vless = u.scheme() == "vless";
    let port = u
        .port()
        .or(if vless { None } else { Some(443) })
        .filter(|v| *v > 0)
        .ok_or("Нет порта")?;
    let params: HashMap<_, _> = u.query_pairs().into_owned().collect();
    let q = |k: &str| params.get(k).map(String::as_str).unwrap_or_default();
    let mut outbound =
        json!({"type":if vless {"vless"} else {"hysteria2"},"server":host,"server_port":port});
    let mut tags: Vec<String> = q("tags")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    let user = decoded(u.username())?;
    if vless {
        outbound["uuid"] = json!(
            Uuid::parse_str(&user)
                .map_err(|_| "Неверный UUID VLESS")?
                .to_string()
        );
        if !matches!(q("encryption"), "" | "none") {
            return Err("Неподдерживаемое шифрование VLESS".into());
        }
        if !q("flow").is_empty() {
            outbound["flow"] = json!(q("flow"))
        }
        let transport = match q("type") {
            "" | "tcp" | "raw" => None,
            "ws" | "httpupgrade" => {
                let mut t = json!({"type":q("type"),"path":q("path")});
                if !q("host").is_empty() {
                    if q("type") == "ws" {
                        t["headers"] = json!({"Host":q("host")})
                    } else {
                        t["host"] = json!(q("host"))
                    }
                }
                Some(t)
            }
            "grpc" => Some(json!({"type":"grpc","service_name":q("serviceName")})),
            "http" | "h2" => Some(
                json!({"type":"http","path":q("path"),"host":q("host").split(',').filter(|s|!s.is_empty()).collect::<Vec<_>>()}),
            ),
            _ => return Err("Неподдерживаемый транспорт VLESS".into()),
        };
        if let Some(t) = transport {
            tags.push(q("type").to_owned());
            outbound["transport"] = t
        }
        if !matches!(q("security"), "" | "none" | "tls" | "reality") {
            return Err("Неизвестный тип защиты VLESS".into());
        }
    } else {
        let password = if let Some(p) = u.password() {
            format!("{user}:{}", decoded(p)?)
        } else {
            user
        };
        if password.is_empty() {
            return Err("Нет пароля Hysteria2".into());
        }
        outbound["password"] = json!(password);
        if !q("obfs").is_empty() {
            outbound["obfs"] = json!({"type":q("obfs"),"password":q("obfs-password")});
        }
    }
    if !vless || matches!(q("security"), "tls" | "reality") {
        let mut tls = json!({"enabled":true});
        if !q("sni").is_empty() {
            tls["server_name"] = json!(q("sni"))
        }
        if !q("alpn").is_empty() {
            tls["alpn"] = json!(q("alpn").split(',').collect::<Vec<_>>())
        }
        if matches!(q("insecure"), "1" | "true") || matches!(q("allowInsecure"), "1" | "true") {
            tls["insecure"] = json!(true);
            tags.push("insecure".into())
        }
        if vless && (!q("fp").is_empty() || q("security") == "reality") {
            tls["utls"] =
                json!({"enabled":true,"fingerprint":if q("fp").is_empty() {"chrome"}else{q("fp")}});
        }
        if q("security") == "reality" && vless {
            if q("pbk").is_empty() {
                return Err("Нет публичного ключа REALITY".into());
            }
            tls["reality"] = json!({"enabled":true,"public_key":q("pbk"),"short_id":q("sid")});
            tags.push("REALITY".into())
        } else {
            tags.push("TLS".into())
        }
        outbound["tls"] = tls;
    }
    let protocol = if vless { "VLESS" } else { "Hysteria2" }.to_owned();
    let id = Uuid::new_v4().to_string();
    let name = decoded(u.fragment().unwrap_or_default())?;
    let name = if name.trim().is_empty() {
        format!("{protocol} {}", &id[..6])
    } else {
        name
    };
    Ok(Node {
        favorite: false,
        subscription: None,
        id,
        name,
        protocol,
        group,
        tags,
        outbound,
        ping: None,
        traffic: 0,
    })
}

fn decode_subscription(body: &str) -> Result<String> {
    let body = body.trim_start_matches('\u{feff}').trim();
    if body.contains("://") {
        return Ok(body.to_owned());
    }
    let compact: String = body.split_whitespace().collect();
    [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|e| String::from_utf8(e.decode(&compact).ok()?).ok())
        .ok_or_else(|| "Ожидаются ссылки или подписка в Base64".into())
}

pub fn import_source(source: Option<String>) -> Result<String> {
    const MAX: u64 = 4 * 1024 * 1024;
    let Some(address) = source else {
        let text = arboard::Clipboard::new()
            .map_err(err)?
            .get_text()
            .map_err(|_| "В буфере нет текста")?;
        if text.len() as u64 > MAX {
            return Err("Буфер больше 4 МБ".into());
        }
        return Ok(text);
    };
    let url = Url::parse(address.trim()).map_err(|_| "Проверьте URL подписки")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Нужна ссылка HTTP или HTTPS".into());
    }
    let mut text = String::new();
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(err)?
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| err(e.without_url()))?
        .take(MAX + 1)
        .read_to_string(&mut text)
        .map_err(err)?;
    if text.len() as u64 > MAX {
        return Err("Подписка больше 4 МБ".into());
    }
    Ok(text)
}

#[cfg(test)]
pub fn fixture() -> Data {
    let mut data = Data::default();
    let lines = format!(
        "vless://{}@127.0.0.1:443?type=ws&security=tls&path=%2Fa&tags=dev#Test%20WS\nhysteria2://{}@localhost:443?sni=localhost#QUIC",
        Uuid::new_v4(),
        Uuid::new_v4()
    );
    data.add(&STANDARD.encode(lines), Group::VPN).unwrap();
    for (target, action) in [
        ("test.exe", Action::Block),
        (r"C:\Apps\client.exe", Action::Proxy),
        ("browser.exe", Action::Direct),
    ] {
        data.upsert(Rule {
            node: None,
            id: String::new(),
            target: target.into(),
            action,
        })
        .unwrap()
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flag_names_survive_import_and_storage() {
        let mut data = Data::default();
        let links = format!(
            "vless://{}@localhost:443#%F0%9F%87%A9%F0%9F%87%AA%20Berlin\nhysteria2://{}@localhost:443#🇳🇱%20Amsterdam",
            Uuid::new_v4(),
            Uuid::new_v4()
        );
        data.add(&STANDARD.encode(links), Group::Default).unwrap();
        let restored: Data = serde_json::from_slice(&serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(restored.nodes[0].name, "🇩🇪 Berlin");
        assert_eq!(restored.nodes[1].name, "🇳🇱 Amsterdam");
    }

    #[test]
    fn parses_both_protocols_and_orders_rules() {
        let mut d = fixture();
        assert_eq!(d.nodes[0].name, "Test WS");
        assert_eq!(d.nodes[0].outbound["transport"]["path"], "/a");
        assert_eq!(d.nodes[1].outbound["tls"]["server_name"], "localhost");
        assert_eq!(d.rules[0].action, Action::Proxy);
        d.upsert(Rule {
            node: None,
            id: String::new(),
            target: "TEST.exe".into(),
            action: Action::Direct,
        })
        .unwrap();
        assert_eq!(d.rules.len(), 3);
        assert_eq!(d.rules[1].action, Action::Direct);
        assert!(parse("vless://bad@localhost:80", Group::Default).is_err());
    }
}
