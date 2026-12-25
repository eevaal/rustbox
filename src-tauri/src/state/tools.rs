use super::{Core, Shared};
use crate::{
    config,
    engine::{Engine, Log},
    model::{Data, Mode, Result, err},
    routing, updater, windows, worker,
};
use reqwest::{Proxy, StatusCode, blocking::Client, redirect::Policy};
use serde_json::{Value, json};
use std::{
    io::Read,
    time::{Duration, Instant},
};
use tauri::State;
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const SPEED_HOST: &str = "speed.cloudflare.com";
const DOWNLOAD_SIZE: u64 = 10_000_000;

// Use a single outbound without the user's direct/process rules. The explicit
// domain route also wins over the generic private-address bypass.
fn isolated_node(data: &Data, id: &str) -> Result<Data> {
    let node = data
        .nodes
        .iter()
        .find(|node| node.id == id)
        .ok_or("Узел не найден")?;
    Ok(Data {
        nodes: vec![node.clone()],
        selected: Some(node.id.clone()),
        routes: vec![routing::proxy_domain(SPEED_HOST)],
        ..Default::default()
    })
}

fn download(port: u16, url: &str, limit: u64) -> Result<Value> {
    let client = Client::builder()
        .no_proxy()
        .proxy(Proxy::all(format!("http://127.0.0.1:{port}")).map_err(err)?)
        .redirect(Policy::none())
        .build()
        .map_err(err)?;
    let start = Instant::now();
    let response = client
        .get(url)
        .timeout(Duration::from_secs(15))
        .header("Accept-Encoding", "identity")
        .send()
        .map_err(|e| {
            format!(
                "Не удалось начать загрузку через узел — {}",
                e.without_url()
            )
        })?;
    if response.status() != StatusCode::OK {
        return Err(format!(
            "Сервис проверки скорости вернул HTTP {}",
            response.status()
        ));
    }
    // On slower links use the actual sample after eight seconds of transfer
    // instead of requiring a full 10 MB before the request deadline.
    let mut body = response.take(limit);
    let mut buffer = [0; 32 * 1024];
    let transfer = Instant::now();
    let mut bytes = 0;
    while bytes < limit && transfer.elapsed() < Duration::from_secs(8) {
        let count = body
            .read(&mut buffer)
            .map_err(|e| format!("Загрузка прервалась — {e}"))?;
        if count == 0 {
            return Err("Сервис вернул неполные данные. Повторите проверку".into());
        }
        bytes += count as u64;
    }
    let elapsed = start.elapsed().as_secs_f64();
    if bytes == 0 || elapsed == 0.0 {
        return Err("Недостаточно данных для измерения".into());
    }
    Ok(json!({"bytes":bytes, "seconds":elapsed, "mbps":bytes as f64 * 8.0 / elapsed / 1e6}))
}

#[tauri::command]
pub async fn speed_test(state: State<'_, Shared>, id: String) -> Result<Value> {
    let shared = state.inner().clone();
    worker(move || {
        let _guard = updater::ENGINE_USE
            .try_lock()
            .map_err(|_| "Дождитесь окончания другого теста или обновления")?;
        let (data, dir) = {
            let core = shared.lock().map_err(err)?;
            if core.closed {
                return Err("RustBox закрывается".into());
            }
            (
                isolated_node(&core.data, &id)?,
                tempfile::tempdir_in(&core.dir).map_err(err)?,
            )
        };
        let engine = Engine::launch(dir.path(), &data, Mode::Proxy, &Log::default())?;
        // The child has already loaded credentials. Do not retain them for the duration of the transfer.
        let _ = std::fs::remove_file(&engine.config.path);
        download(
            engine.config.mixed,
            &format!("https://{SPEED_HOST}/__down?bytes={DOWNLOAD_SIZE}"),
            DOWNLOAD_SIZE,
        )
    })
    .await
}

fn proxy_matches(port: u16) -> bool {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
    else {
        return false;
    };
    key.get_value::<u32, _>("ProxyEnable").ok() == Some(1)
        && key
            .get_value::<String, _>("ProxyServer")
            .is_ok_and(|s| s == format!("127.0.0.1:{port}"))
}

pub fn diagnostics(core: &Core) -> Value {
    let mut checks = vec![];
    let mut add = |title: &str, status: &str, text: &str| {
        checks.push(json!({"title":title,"status":status,"text":text}))
    };
    match config::binary() {
        Ok(_) => add("sing-box", "ok", "Исполняемый файл найден"),
        Err(e) => add("sing-box", "error", &e),
    }
    match windows::elevated() {
        Ok(true) => add("Права TUN", "ok", "Запущено от имени администратора"),
        Ok(false) => add(
            "Права TUN",
            "info",
            "Для TUN перезапустите RustBox от имени администратора",
        ),
        Err(e) => add("Права TUN", "error", &e),
    }
    if let Some(engine) = &core.engine {
        if !core.stats.is_null() {
            add("Clash API", "ok", "Локальный API передаёт статистику");
        } else if engine.sample_overdue() {
            add(
                "Clash API",
                "error",
                "Статистика не поступает. Переподключитесь и проверьте журнал",
            );
        } else {
            add("Clash API", "info", "Ожидание данных");
        }
        if engine.mode == Mode::Proxy {
            if proxy_matches(engine.config.mixed) {
                add(
                    "Прокси Windows",
                    "ok",
                    "Системный прокси направлен на RustBox",
                );
            } else {
                add(
                    "Прокси Windows",
                    "error",
                    "Настройки Windows изменились. Включите Proxy заново",
                );
            }
        }
    } else {
        add(
            "Подключение",
            "info",
            "Режим Off. Для проверки локального API включите Proxy или TUN",
        );
    }
    match core
        .data
        .nodes
        .iter()
        .find(|node| Some(&node.id) == core.data.selected.as_ref())
    {
        None => add("Узел", "info", "Добавьте и выберите узел"),
        Some(node) => match node.ping {
            None => add("URL Test", "info", "Нет замера. Нажмите «Проверить»"),
            Some(ping) if ping < 0 => add(
                "URL Test",
                "error",
                "Последняя проверка не прошла. Проверьте сеть и доступность узла или выберите другой",
            ),
            Some(ping) => add("URL Test", "ok", &format!("Последняя задержка — {ping} мс")),
        },
    }
    json!(checks)
}

// Reuse Auto Failover measurements when enabled. Do not contact a server in Off.
pub fn check_connection(shared: &Shared) {
    let (api, id) = {
        let Ok(core) = shared.lock() else { return };
        let (Some(engine), Some(id)) = (&core.engine, &core.data.selected) else {
            return;
        };
        if core.closed || core.data.auto_failover {
            return;
        }
        (engine.api.clone(), id.clone())
    };
    let result = api.test(&id);
    if let Ok(mut core) = shared.lock()
        && !core.closed
        && !core.data.auto_failover
        && core.data.selected.as_ref() == Some(&id)
        && core
            .engine
            .as_ref()
            .is_some_and(|e| e.api.same_session(&api))
        && let Some(node) = core.data.nodes.iter_mut().find(|n| n.id == id)
    {
        let previous = node.ping;
        node.ping = Some(result.unwrap_or(-1));
        if previous != Some(-1) && node.ping == Some(-1) {
            core.log
                .push("Диагностика — активный узел не прошёл URL Test".into());
        }
    }
}

#[tauri::command]
pub async fn diagnose(state: State<'_, Shared>) -> Result<()> {
    let shared = state.inner().clone();
    worker(move || {
        let id = shared
            .lock()
            .map_err(err)?
            .data
            .selected
            .clone()
            .ok_or("Выберите узел")?;
        super::test_nodes(&shared, vec![id])
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener, thread};

    #[test]
    fn diagnostics_handles_off_and_distinguishes_unchecked_from_failed() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path().into()).unwrap();
        core.data = crate::model::fixture();
        for (ping, expected) in [(None, "info"), (Some(-1), "error"), (Some(20), "ok")] {
            core.data.nodes[0].ping = ping;
            let report = diagnostics(&core);
            assert_eq!(
                report
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row["title"] == "URL Test")
                    .unwrap()["status"],
                expected
            );
            assert!(!report.to_string().contains("password"));
        }
        let shared = std::sync::Arc::new(std::sync::Mutex::new(core));
        check_connection(&shared);
        assert_eq!(shared.lock().unwrap().data.nodes[0].ping, Some(20));
    }

    #[test]
    fn speed_test_locks_to_one_outbound_without_user_rules() {
        let data = crate::model::fixture();
        let target = &data.nodes[1].id;
        let isolated = isolated_node(&data, target).unwrap();
        assert!(isolated.rules.is_empty());
        assert!(isolated_node(&data, "missing").is_err());
        let dir = tempfile::tempdir().unwrap();
        let config = config::Config::checked(dir.path(), &isolated, Mode::Proxy).unwrap();
        let value: Value = serde_json::from_slice(&std::fs::read(&config.path).unwrap()).unwrap();
        assert_eq!(value["outbounds"][1]["outbounds"], json!([target]));
        assert_eq!(value["route"]["rules"][0]["outbound"], "proxy");
        assert!(value["route"]["rules"][0].to_string().contains(SPEED_HOST));
    }

    #[test]
    fn download_rejects_redirects_and_short_responses_and_limits_bytes() {
        for (status, size, success) in [
            ("302 Found", 10, false),
            ("200 OK", 1, false),
            ("200 OK", 20, true),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = thread::spawn(move || {
                let (mut client, _) = listener.accept().unwrap();
                let mut buf = [0; 1024];
                let _ = client.read(&mut buf).unwrap();
                write!(client, "HTTP/1.1 {status}\r\nContent-Length: {size}\r\nLocation: /redirect\r\nConnection: close\r\n\r\n{}", "a".repeat(size)).unwrap();
            });
            let result = download(port, "http://127.0.0.1:1/", 10);
            server.join().unwrap();
            assert_eq!(result.is_ok(), success);
            if let Ok(v) = result {
                assert_eq!(v["bytes"], 10);
                assert!(v["mbps"].as_f64().unwrap() > 0.0);
            }
        }
    }
}
