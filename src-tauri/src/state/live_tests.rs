use super::*;
use crate::model::fixture;
use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Duration,
};

// A real HTTP CONNECT target, reached only through a selected outbound.
fn endpoint() -> (u16, std::sync::mpsc::Receiver<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    listener.set_nonblocking(true).unwrap();
    thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            if let Ok((mut conn, _)) = listener.accept() {
                let _ = conn.set_read_timeout(Some(Duration::from_secs(1)));
                if conn.read(&mut [0; 2048]).unwrap_or(0) > 0 {
                    if tx.send(()).is_err() {
                        break;
                    }
                    let _ = conn.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
                }
            } else {
                thread::sleep(Duration::from_millis(5))
            }
        }
    });
    (port, rx)
}

fn request(port: u16) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    stream
        .write_all(b"CONNECT test.invalid:443 HTTP/1.1\r\nHost: test.invalid:443\r\n\r\nhello")
        .unwrap();
    let _ = stream.read(&mut [0; 2048]);
    let _ = stream.read(&mut [0; 2048]);
}

#[test]
fn balance_then_pin_and_reload_without_restarting() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path().into()).unwrap();
    let mut data = fixture();
    let (a, rx_a) = endpoint();
    let (b, rx_b) = endpoint();
    for (node, port) in data.nodes.iter_mut().zip([a, b]) {
        node.outbound = json!({"type":"http","server":"127.0.0.1","server_port":port});
        data.policy.pool.push(node.id.clone());
    }
    let log = Log::default();
    let engine = Engine::launch(dir.path(), &data, Mode::Proxy, &log)
        .unwrap_or_else(|e| panic!("{e} {:?}", log.lines()));
    let port = engine.config.mixed;
    let pid = engine.child.id();
    core.engine = Some(engine);
    core.data = data;
    for _ in 0..16 {
        request(port)
    }
    assert!(
        rx_a.try_iter().count() > 0 && rx_b.try_iter().count() > 0,
        "{:?}",
        log.lines()
    );
    let apply = |core: &mut Core, change: Value| {
        core.apply(serde_json::from_value(change).unwrap(), None)
            .unwrap()
    };
    apply(
        &mut core,
        json!({"kind":"route","action":{"op":"save","rule":{"id":"","enabled":true,"kind":"domain","value":"test.invalid","ports":"","network":"any","action":"block"}}}),
    );
    let start = Instant::now();
    loop {
        request(port);
        if rx_a.recv_timeout(Duration::from_millis(100)).is_err() && rx_b.try_recv().is_err() {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            log.lines()
        );
    }
    let id = core.data.nodes[1].id.clone();
    let path = std::env::current_exe().unwrap();
    apply(
        &mut core,
        json!({"kind":"saveRule","rule":{"id":"","target":path,"action":"proxy","node":id}}),
    );
    let start = Instant::now();
    loop {
        request(port);
        if rx_b.recv_timeout(Duration::from_millis(100)).is_ok() {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            log.lines()
        );
    }
    assert!(rx_a.try_recv().is_err());
    assert_eq!(core.engine.as_ref().unwrap().child.id(), pid);
    core.detach();
}

#[test]
fn lan_proxy_requires_credentials_and_matching_source() {
    use crate::config::Config;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::net::TcpListener;
    let dir = tempfile::tempdir().unwrap();
    let mut data = fixture();
    let (target, rx) = endpoint();
    data.nodes[0].outbound = json!({"type":"http","server":"127.0.0.1","server_port":target});
    let password = uuid::Uuid::new_v4().to_string();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    data.sharing = Some(crate::network::Sharing {
        network: "test".into(),
        address: "192.168.10.1".parse().unwrap(),
        prefix: 24,
        port,
        username: "user".into(),
        password: password.clone(),
    });
    let config = Config::checked(dir.path(), &data, Mode::Proxy).unwrap();
    let mut v: Value = serde_json::from_slice(&fs::read(&config.path).unwrap()).unwrap();
    assert_eq!(v["inbounds"][1]["listen"], "192.168.10.1");
    assert_eq!(
        v["route"]["rules"][1]["source_ip_cidr"][0],
        "192.168.10.0/24"
    );
    // Keep this test isolated from all actual LAN interfaces.
    v["inbounds"][1]["listen"] = json!("127.0.0.1");
    v["route"]["rules"][1]["source_ip_cidr"] = json!(["127.0.0.1/32"]);
    Config::write_checked(&config.path, &v).unwrap();
    drop(listener);
    let _engine = Engine::launch_checked(dir.path(), config, Mode::Proxy, &Log::default()).unwrap();
    let connect = |auth: String| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(
            stream,
            "CONNECT test.invalid:443 HTTP/1.1\r\nHost: test.invalid:443\r\n{auth}\r\nhello"
        )
        .unwrap();
        let mut buf = [0; 1024];
        let count = stream.read(&mut buf).unwrap_or(0);
        String::from_utf8_lossy(&buf[..count]).into_owned()
    };
    assert!(connect(String::new()).contains("407"));
    assert!(rx.try_recv().is_err());
    let header = format!(
        "Proxy-Authorization: Basic {}\r\n",
        STANDARD.encode(format!("user:{password}"))
    );
    assert!(connect(header).contains("200"));
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
}
