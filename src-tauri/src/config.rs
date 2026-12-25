use crate::model::{Action, Data, Mode, Result, err};
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpListener,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub fn binary() -> Result<PathBuf> {
    let exe = std::env::current_exe()
        .map_err(err)?
        .with_file_name("sing-box.exe");
    if exe.is_file() {
        return Ok(exe);
    }
    #[cfg(any(debug_assertions, test))]
    {
        let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("bin/sing-box.exe");
        if dev.is_file() {
            return Ok(dev);
        }
    }
    Err("Поместите sing-box.exe рядом с RustBox или в src-tauri/bin для разработки".into())
}

pub fn command() -> Result<Command> {
    let mut c = Command::new(binary()?);
    c.creation_flags(CREATE_NO_WINDOW).arg("--disable-color");
    Ok(c)
}

pub struct Config {
    pub api: u16,
    pub mixed: u16,
    pub secret: String,
    pub path: PathBuf,
}

impl Drop for Config {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Config {
    pub fn checked(dir: &Path, data: &Data, mode: Mode) -> Result<Self> {
        let api = TcpListener::bind(("127.0.0.1", 0)).map_err(err)?;
        let mixed = TcpListener::bind(("127.0.0.1", 0)).map_err(err)?;
        let config = Config {
            api: api.local_addr().map_err(err)?.port(),
            mixed: mixed.local_addr().map_err(err)?.port(),
            secret: Uuid::new_v4().to_string(),
            path: dir.join("config.json"),
        };
        let value = config.generate(data, mode)?;
        fs::write(
            &config.path,
            serde_json::to_vec_pretty(&value).map_err(err)?,
        )
        .map_err(err)?;
        let output = command()?
            .args(["check", "-c"])
            .arg(&config.path)
            .output()
            .map_err(err)?;
        if !output.status.success() {
            return Err(format!(
                "sing-box check — {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(config)
    }

    fn generate(&self, data: &Data, mode: Mode) -> Result<Value> {
        let active = data.selected.as_ref().ok_or("Сначала импортируйте узел")?;
        let mut outbounds = vec![
            json!({"type":"direct","tag":"direct"}),
            json!({
                "type":"selector","tag":"proxy","default":active,"interrupt_exist_connections":true,
                "outbounds":data.nodes.iter().map(|n|&n.id).collect::<Vec<_>>()
            }),
        ];
        for n in &data.nodes {
            let mut ob = n.outbound.clone();
            ob["tag"] = json!(n.id);
            outbounds.push(ob);
        }
        let mut rules = Vec::new();
        for r in &data.rules {
            let mut rule = match r.action {
                Action::Block => json!({"action":"reject"}),
                a => json!({"action":"route","outbound":a}),
            };
            let field = if Path::new(&r.target).is_absolute() {
                "process_path"
            } else {
                "process_name"
            };
            rule[field] = json!([r.target]);
            rules.push(rule);
        }
        let reverse_mapping =
            crate::routing::append_rules(&data.routes, &mut rules, mode == Mode::TUN)?;
        let inbound = if mode == Mode::TUN {
            rules.push(json!({"port":53,"action":"hijack-dns"}));
            json!({"type":"tun","tag":"tun-in","interface_name":"RustBox","address":["172.19.0.1/30","fdfe:dcba:9876::1/126"],"auto_route":true,"strict_route":true})
        } else {
            json!({"type":"mixed","tag":"mixed-in","listen":"127.0.0.1","listen_port":self.mixed})
        };
        rules.push(json!({"ip_is_private":true,"action":"route","outbound":"direct"}));
        Ok(json!({
            "log":{"level":"info","timestamp":true},
            "dns":{"servers":[{"type":"local","tag":"local"}],"reverse_mapping":reverse_mapping},
            "inbounds":[inbound], "outbounds":outbounds,
            "route":{"rules":rules,"final":"proxy","auto_detect_interface":true,"find_process":true,"default_domain_resolver":"local"},
            "experimental":{"clash_api":{"external_controller":format!("127.0.0.1:{}",self.api),"secret":self.secret}}
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_both_modes_with_sing_box() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let data = crate::model::fixture();
        for mode in [Mode::Proxy, Mode::TUN] {
            let c = Config::checked(&dir, &data, mode).unwrap();
            let v: Value = serde_json::from_slice(&fs::read(&c.path).unwrap()).unwrap();
            let rules = &v["route"]["rules"];
            assert_eq!(rules[0]["process_path"][0], data.rules[0].target);
            assert_eq!(rules[1]["action"], "reject");
            assert_eq!(rules[2]["outbound"], "direct");
        }
        fs::remove_dir(dir).unwrap();
    }
}
