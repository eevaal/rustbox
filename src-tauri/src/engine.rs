use crate::{
    config::{Config, command},
    model::{Data, Mode, Result, err},
    windows,
};
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read},
    os::windows::io::OwnedHandle,
    path::Path,
    process::{Child, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<VecDeque<String>>>);
impl Log {
    pub fn push(&self, msg: String) {
        let mut lines = self.0.lock().unwrap();
        if lines.len() >= 300 {
            lines.pop_front();
        }
        lines.push_back(msg);
    }
    fn capture(&self, pipe: impl Read + Send + 'static) {
        let log = self.clone();
        thread::spawn(move || {
            for line in BufReader::new(pipe)
                .lines()
                .map_while(std::result::Result::ok)
            {
                log.push(line)
            }
        });
    }
    pub fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().cloned().collect()
    }
}

#[derive(Clone)]
pub struct Api {
    client: Client,
    base: String,
    secret: String,
}
impl Api {
    pub fn same_session(&self, other: &Self) -> bool {
        self.secret == other.secret
    }

    pub fn select(&self, id: &str) -> Result<()> {
        self.client
            .put(format!("{}/proxies/proxy", self.base))
            .bearer_auth(&self.secret)
            .json(&json!({"name":id}))
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| err(e.without_url()))?;
        Ok(())
    }

    fn get(&self, path: &str) -> RequestBuilder {
        self.client
            .get(format!("{}/{}", self.base, path))
            .bearer_auth(&self.secret)
    }
    pub fn test(&self, id: &str) -> Result<i64> {
        self.test_url(id, "https://www.gstatic.com/generate_204")
    }

    pub fn test_url(&self, id: &str, url: &str) -> Result<i64> {
        let v = self
            .get(&format!("proxies/{id}/delay"))
            .query(&[("url", url), ("timeout", "5000")])
            .timeout(Duration::from_secs(7))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json::<Value>())
            .map_err(|e| err(e.without_url()))?;
        v["delay"]
            .as_i64()
            .ok_or_else(|| "Нет результата URL Test".into())
    }
}

pub struct Engine {
    pub config: Config,
    pub api: Api,
    pub mode: Mode,
    pub child: Child,
    job: Option<OwnedHandle>,
    last: (Instant, u64, u64),
}

impl Engine {
    pub fn sample_overdue(&self) -> bool {
        self.last.0.elapsed() > Duration::from_secs(5)
    }

    pub fn launch(dir: &Path, data: &Data, mode: Mode, log: &Log) -> Result<Self> {
        if mode == Mode::TUN && !windows::elevated()? {
            return Err("Для TUN запустите RustBox от имени администратора".into());
        }
        let config = Config::checked(dir, data, mode)?;
        Self::launch_checked(dir, config, mode, log)
    }

    pub(crate) fn launch_checked(
        dir: &Path,
        config: Config,
        mode: Mode,
        log: &Log,
    ) -> Result<Self> {
        let api = Api {
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_millis(900))
                .build()
                .map_err(err)?,
            base: format!("http://127.0.0.1:{}", config.api),
            secret: config.secret.clone(),
        };
        let mut child = command()?
            .current_dir(dir)
            .args(["run", "-c"])
            .arg(&config.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(err)?;
        let job = windows::job(&child).inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })?;
        log.capture(child.stdout.take().unwrap());
        log.capture(child.stderr.take().unwrap());
        let mut engine = Self {
            child,
            mode,
            job: Some(job),
            config,
            api,
            last: (Instant::now(), 0, 0),
        };
        let start = Instant::now();
        loop {
            if let Some(status) = engine.child.try_wait().map_err(err)? {
                return Err(format!("sing-box завершился ({status}). Откройте журнал"));
            }
            if engine
                .api
                .get("version")
                .send()
                .is_ok_and(|r| r.status().is_success())
            {
                std::fs::remove_file(&engine.config.path).map_err(err)?;
                return Ok(engine);
            }
            if start.elapsed() > Duration::from_secs(10) {
                return Err("Clash API не ответил за 10 секунд".into());
            }
            thread::sleep(Duration::from_millis(60));
        }
    }

    pub fn sample(&mut self) -> Result<(Value, u64)> {
        let v = self
            .api
            .get("connections")
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json::<Value>())
            .map_err(err)?;
        let down = v["downloadTotal"]
            .as_u64()
            .ok_or("Clash API не вернул downloadTotal")?;
        let up = v["uploadTotal"]
            .as_u64()
            .ok_or("Clash API не вернул uploadTotal")?;
        let dt = self.last.0.elapsed().as_secs_f64().max(0.001);
        let rx = down.saturating_sub(self.last.1);
        let tx = up.saturating_sub(self.last.2);
        self.last = (Instant::now(), down, up);
        let connections: Vec<_> = v["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .map(connection_info)
            .collect();
        Ok((
            json!({"rx":(rx as f64/dt) as u64,"tx":(tx as f64/dt) as u64,"down":down,"up":up,"connections":connections}),
            rx + tx,
        ))
    }
}

// Keep the inspector payload explicit. Metadata may also include user credentials.
fn connection_info(c: &Value) -> Value {
    let m = &c["metadata"];
    let path = m["processPath"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| m["process"].as_str())
        .unwrap_or_default();
    json!({
        "id": c["id"], "path": path, "host": m["host"].as_str().unwrap_or_default(),
        "down": c["download"].as_u64().unwrap_or_default(), "up": c["upload"].as_u64().unwrap_or_default(),
        "network": m["network"], "inbound": m["type"], "source": m["sourceIP"], "sourcePort": m["sourcePort"],
        "destination": m["destinationIP"], "destinationPort": m["destinationPort"],
        "start": c["start"], "rule": c["rule"], "rulePayload": c["rulePayload"], "chains": c["chains"],
    })
}
impl Drop for Engine {
    fn drop(&mut self) {
        drop(self.job.take());
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspector_only_exposes_connection_metadata() {
        let value = connection_info(&json!({
            "id": "test", "chains":["proxy","node"], "rule":"domain", "start":"2026-01-01T00:00:00Z",
            "metadata":{"process":"app.exe","network":"udp","sourceIP":"::1","destinationPort":53,
                "inboundUser":"do-not-include","password":"do-not-include"}
        }));
        assert_eq!(value["path"], "app.exe");
        assert_eq!(value["destinationPort"], 53);
        assert_eq!(value["chains"][1], "node");
        assert!(!value.to_string().contains("do-not-include"));
    }
    #[test]
    fn real_local_engine_and_job_cleanup() {
        use std::{fs, io::Write, net::TcpListener};
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let data = crate::model::fixture();
        let log = Log::default();
        let mut e = Engine::launch(&dir, &data, Mode::Proxy, &log)
            .unwrap_or_else(|s| panic!("{s} {:?}", log.lines()));
        let info = e
            .api
            .get("proxies/proxy")
            .send()
            .unwrap()
            .json::<Value>()
            .unwrap();
        assert_eq!(info["now"], data.nodes[0].id);
        e.api.select(&data.nodes[1].id).unwrap();
        let switched = e
            .api
            .get("proxies/proxy")
            .send()
            .unwrap()
            .json::<Value>()
            .unwrap();
        assert_eq!(switched["now"], data.nodes[1].id);
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        let (release, wait) = std::sync::mpsc::channel::<()>();
        thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut buf = [0; 2048];
            let _ = stream.read(&mut buf);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nO")
                .unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            stream.write_all(b"K").unwrap();
        });
        let response = Client::builder()
            .timeout(Duration::from_secs(5))
            .proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{}", e.config.mixed)).unwrap())
            .build()
            .unwrap()
            .get(url)
            .send()
            .unwrap();
        let (stats, bytes) = e.sample().unwrap();
        release.send(()).unwrap();
        assert_eq!(response.text().unwrap(), "OK");
        assert!(bytes > 0);
        assert!(
            stats["connections"][0]["path"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .ends_with(".exe"),
            "{stats}"
        );
        drop(e.job.take());
        let start = Instant::now();
        while e.child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::yield_now()
        }
        drop(e);
        fs::remove_dir(dir).unwrap();
    }
}
