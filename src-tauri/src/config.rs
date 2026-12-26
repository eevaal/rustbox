use crate::model::{Data, Mode, Result, err};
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
    files: tempfile::TempDir,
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
            files: tempfile::Builder::new()
                .prefix("rules-")
                .tempdir_in(dir)
                .map_err(err)?,
            api: api.local_addr().map_err(err)?.port(),
            mixed: mixed.local_addr().map_err(err)?.port(),
            secret: Uuid::new_v4().to_string(),
            path: dir.join("config.json"),
        };
        config.validate(data, mode, config.files.path(), &config.path)?;
        Ok(config)
    }

    pub fn reload(&self, data: &Data, mode: Mode) -> Result<()> {
        let stage = tempfile::tempdir_in(self.files.path()).map_err(err)?;
        let sets = self.validate(data, mode, stage.path(), &stage.path().join("config.json"))?;
        crate::live::publish(self.files.path(), stage.path(), &sets)
    }

    fn validate(
        &self,
        data: &Data,
        mode: Mode,
        dir: &Path,
        path: &Path,
    ) -> Result<crate::live::Sets> {
        let (sets, rules) = crate::live::compile(data, mode == Mode::TUN)?;
        let sources = crate::live::write(dir, &sets)?;
        let value = self.generate(data, mode, rules, sources)?;
        Self::write_checked(path, &value)?;
        Ok(sets)
    }

    pub(crate) fn write_checked(path: &Path, value: &Value) -> Result<()> {
        fs::write(path, serde_json::to_vec(value).map_err(err)?).map_err(err)?;
        let output = command()?
            .args(["check", "-c"])
            .arg(path)
            .output()
            .map_err(err)?;
        if !output.status.success() {
            return Err(format!(
                "sing-box check — {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(())
    }

    fn generate(
        &self,
        data: &Data,
        mode: Mode,
        mut rules: Vec<Value>,
        sources: Vec<Value>,
    ) -> Result<Value> {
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
        let inbound = if mode == Mode::TUN {
            rules.push(json!({"port":53,"action":"hijack-dns"}));
            json!({"type":"tun","tag":"tun-in","interface_name":"RustBox","address":["172.19.0.1/30","fdfe:dcba:9876::1/126"],"auto_route":true,"strict_route":true})
        } else {
            json!({"type":"mixed","tag":"mixed-in","listen":"127.0.0.1","listen_port":self.mixed})
        };
        rules.push(json!({"ip_is_private":true,"action":"route","outbound":"direct"}));
        crate::live::balance(&data.policy.pool, &mut rules);
        let mut inbounds = vec![inbound];
        if let Some(share) = &data.sharing {
            let subnet = share.subnet()?;
            inbounds.push(
                json!({"type":"mixed","tag":"lan","listen":share.address,"listen_port":share.port,
                "users":[{"username":share.username,"password":share.password}]}),
            );
            // LAN clients never inherit local application exceptions or private bypass.
            rules.insert(0, json!({"inbound":["lan"],"action":"reject"}));
            rules.insert(0,json!({"inbound":["lan"],"source_ip_cidr":[subnet],"action":"route","outbound":"proxy"}));
            rules.insert(
                0,
                json!({"inbound":["lan"],"ip_is_private":true,"action":"reject"}),
            );
        }
        let mut dns = json!({"servers":[{"type":"local","tag":"local","prefer_go":data.kill_switch}],"reverse_mapping":mode==Mode::TUN});
        if data.kill_switch && mode == Mode::TUN {
            // Keep the local resolver for bootstrap of VPN server hostnames.
            // Captured application DNS must fail closed with the selected node.
            dns["servers"].as_array_mut().unwrap().push(
                json!({"type":"https","tag":"protected","server":"1.1.1.1","detour":"proxy"}),
            );
            dns["final"] = json!("protected");
        }
        Ok(json!({
            "log":{"level":"info","timestamp":true},
            "dns":dns,
            "inbounds":inbounds, "outbounds":outbounds,
            "route":{"rule_set":sources,"rules":rules,"final":"proxy","auto_detect_interface":true,"find_process":true,"default_domain_resolver":"local"},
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
        let mut data = crate::model::fixture();
        data.kill_switch = true;
        data.policy.pool = data.nodes.iter().map(|n| n.id.clone()).collect();
        data.policy
            .sites
            .insert("test.invalid".into(), data.nodes[1].id.clone());
        for mode in [Mode::Proxy, Mode::TUN] {
            let c = Config::checked(&dir, &data, mode).unwrap();
            let v: Value = serde_json::from_slice(&fs::read(&c.path).unwrap()).unwrap();
            let rules = &v["route"]["rules"];
            assert_eq!(rules[0]["action"], "reject");
            assert_eq!(rules[1]["outbound"], "proxy");
            assert_eq!(rules[2]["outbound"], "direct");
            let (sets, _) = crate::live::compile(&data, mode == Mode::TUN).unwrap();
            assert_eq!(
                sets["app-proxy"]["rules"][0]["process_path"][0],
                data.rules[0].target
            );
        }
        fs::remove_dir(dir).unwrap();
    }
}
