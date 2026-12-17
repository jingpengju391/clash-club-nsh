//! Standalone, offline contract fixture. A copy of this test executable
//! impersonates the sidecar and serves only the private socket in a temp dir.
//! Neither a real subscription nor a real core is ever used here.
#[cfg(unix)]
use anyhow::Result;

#[cfg(unix)]
fn main() -> Result<()> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("-v")) {
        let os = if cfg!(target_os = "macos") {
            "darwin"
        } else {
            "linux"
        };
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "amd64"
        };
        println!("Mihomo Meta v1.19.0 {os} {arch} with offline-fixture");
        return Ok(());
    }
    let first = std::env::args_os().nth(1);
    if matches!(
        first.as_deref().and_then(|s| s.to_str()),
        Some(s) if s == "-d" || s.ends_with("ipc.sock")
    ) {
        return fake_sidecar();
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(lifecycle())
}

#[cfg(not(unix))]
fn main() {}

#[cfg(unix)]
fn serve_http(
    mut stream: impl std::io::Read + std::io::Write,
    selected: &mut &'static str,
    reads: &mut usize,
) -> Result<()> {
    use std::{
        fs,
        io::{BufRead, BufReader, Read},
    };
    let mut reader = BufReader::new(&mut stream);
    let mut first = String::new();
    if reader.read_line(&mut first)? == 0 {
        return Ok(());
    }
    let mut len = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") {
            len = n.trim().parse()?
        }
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body)?;
    let text = fs::read_to_string("config.yaml")?;
    let routes;
    let (code, value) = if first.starts_with("GET /version ") {
        ("200 OK", r#"{"version":"offline-fixture"}"#)
    } else if first.starts_with("GET /proxies ") {
        *reads += 1;
        fs::write("proxy-reads", reads.to_string())?;
        routes = serde_json::json!({"proxies":{
            "Fixture": {"type":"Selector", "now":*selected, "all":["A","B","C","D"]},
            "A": {"history":[{"delay":12}]}
        }})
        .to_string();
        ("200 OK", routes.as_str())
    } else if first.starts_with("PUT /proxies/Fixture ") {
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body)?["name"],
            "B"
        );
        *selected = "B";
        ("200 OK", "{}")
    } else if first.starts_with("GET /proxies/B/delay?") {
        ("200 OK", r#"{"delay":29}"#)
    } else if first.starts_with("GET /configs ") {
        (
            "200 OK",
            r#"{"mode":"rule","mixed-port":0,"port":0,"socks-port":0}"#,
        )
    } else if first.starts_with("PUT /configs?") && text.contains("reject-at-reload") {
        ("400 Bad Request", "{}")
    } else if first.starts_with("PUT /configs?") {
        fs::write("last-accepted.yaml", &text)?;
        ("200 OK", "{}")
    } else {
        ("404 Not Found", "{}")
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {code}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{value}",
        value.len()
    );
    Ok(())
}

#[cfg(unix)]
fn fake_embedded(addr: &str) -> Result<()> {
    use clash_party_native::engine::process::concord::{
        initiate_handshake, read_frame, write_frame,
    };
    use std::{
        fs,
        io::BufRead,
        net::TcpListener,
        sync::{Arc, Mutex},
    };
    let mut token = String::new();
    std::io::stdin().lock().read_line(&mut token)?;
    let token = token.trim_end_matches(['\r', '\n']).to_owned();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let selected = Arc::new(Mutex::new("A"));
    let reads = Arc::new(Mutex::new(0usize));

    rt.block_on(async move {
        let mut stream = tokio::net::UnixStream::connect(addr).await?;
        initiate_handshake(&mut stream, token.as_bytes()).await?;
        loop {
            let Ok(raw) = read_frame(&mut stream).await else {
                break;
            };
            let req: serde_json::Value = serde_json::from_slice(&raw)?;
            let id = req["id"].clone();
            let method = req["method"].as_str().unwrap_or_default();
            let params = &req["params"];
            let reply = match method {
                "core.hello" | "core.init" | "engine.start" => serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {}
                }),
                "config.validate" => {
                    let path = params["profile"]["path"].as_str().unwrap_or_default();
                    let text = fs::read_to_string(path)?;
                    if text.contains("reject-at-check") {
                        serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "issues": [{
                                    "message": "rules[3] [GEOIP,CN,DIRECT] error: can't remove invalid MMDB: fixture-private"
                                }]
                            }
                        })
                    } else {
                        serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": { "issues": [] }
                        })
                    }
                }
                "config.apply" => {
                    let path = params["profile"]["path"].as_str().unwrap_or_default();
                    let text = fs::read_to_string(path)?;
                    if text.contains("reject-at-reload") {
                        serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32000, "message": "reject-at-reload" }
                        })
                    } else {
                        if fs::metadata("last-accepted.yaml").is_ok() || params["host"].is_null() {
                            fs::write("last-accepted.yaml", &text)?;
                        }
                        if let Some(ctl) = params["host"]["externalController"].as_str() {
                            let listener = TcpListener::bind(ctl)?;
                            let sel = Arc::clone(&selected);
                            let rd = Arc::clone(&reads);
                            std::thread::spawn(move || {
                                for s in listener.incoming() {
                                    let Ok(s) = s else { break };
                                    let mut cur_sel = *sel.lock().unwrap();
                                    let mut cur_rd = *rd.lock().unwrap();
                                    let _ = serve_http(s, &mut cur_sel, &mut cur_rd);
                                    *sel.lock().unwrap() = cur_sel;
                                    *rd.lock().unwrap() = cur_rd;
                                }
                            });
                        }
                        serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": { "warnings": [] }
                        })
                    }
                }
                _ => serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": "method not found" }
                }),
            };
            write_frame(&mut stream, &serde_json::to_vec(&reply)?).await?;
        }
        Ok::<(), anyhow::Error>(())
    })
}

#[cfg(unix)]
fn fake_sidecar() -> Result<()> {
    use std::{fs, os::unix::net::UnixListener};
    let args = std::env::args().collect::<Vec<_>>();
    if args.get(1).is_some_and(|s| s.ends_with("ipc.sock")) {
        #[cfg(target_os = "macos")]
        if fs::remove_file("fail-start-once").is_ok() {
            eprintln!("fixture first restart failed");
            std::process::exit(3);
        }
        return fake_embedded(&args[1]);
    }
    if args.get(3).map(String::as_str) == Some("-t") {
        let text = fs::read_to_string(&args[5])?;
        if text.contains("reject-at-check") {
            eprintln!("warning: fixture-private");
            println!(
                "level=error msg=\"rules[3] [GEOIP,CN,DIRECT] error: can't remove invalid MMDB: fixture-private\""
            );
            std::process::exit(1)
        }
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if fs::remove_file("fail-start-once").is_ok() {
        eprintln!("fixture first restart failed");
        std::process::exit(3);
    }
    if args[0].ends_with("mihomo-alpha") {
        println!("fixture startup");
        eprintln!("fixture failed");
        std::process::exit(2)
    }
    let mut selected = "A";
    let mut reads = 0;
    assert_eq!(args[3], "-ext-ctl-unix");
    let listener = UnixListener::bind(&args[4])?;
    for stream in listener.incoming() {
        serve_http(stream?, &mut selected, &mut reads)?;
    }
    Ok(())
}

#[cfg(unix)]
async fn lifecycle() -> Result<()> {
    use clash_party_native::{
        config::{
            Catalog, Document, Kind,
            aggregate::{Input, Source},
            core::Core,
            parse, string,
        },
        engine::{
            events::{Action, Change, Editor, Event, Page, Status},
            service::Client,
        },
        storage::Workspace,
    };
    use serde_json::json;
    use std::{fs, time::Duration};
    use tokio::{sync::mpsc::Receiver, time::timeout};
    async fn result(rx: &mut Receiver<Event>) -> Result<Status> {
        loop {
            match timeout(Duration::from_secs(5), rx.recv()).await? {
                Some(Event::Ready(state)) => return Ok(state),
                Some(Event::Failure(err)) => anyhow::bail!(err),
                None => anyhow::bail!("service exited"),
                _ => {}
            }
        }
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("sidecar"))?;
    fs::copy(std::env::current_exe()?, root.join("sidecar/concord"))?;
    fs::create_dir(root.join("cores"))?;
    fs::copy(std::env::current_exe()?, root.join("cores/mihomo-alpha"))?;
    let ws = Workspace::open(root.into())?;
    let catalog = Catalog::load(&ws)?;
    let mut draft = catalog.draft();
    // The fake core reports zero for a mixed port already held by another app.
    let occupied = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let mixed = occupied.local_addr()?.port();
    draft.catalog.control["mixed-port"] = json!(mixed);
    draft.catalog.control["port"] = json!(0);
    draft.catalog.control["socks-port"] = json!(0);
    draft.catalog.app["enableTrafficLogger"] = json!(false);
    draft.catalog.app["autoCloseConnection"] = json!(false);
    let original = "rules: ['MATCH,DIRECT']\n";
    let id = draft.add(Kind::Profile, json!({"name":"offline"}), original.into())?;
    draft.save_indices(&catalog)?;
    ws.stage(&draft.changes)?.commit()?;
    drop(ws);
    let (client, mut rx) = Client::start(root.into(), root.into())?;
    let initial = result(&mut rx).await?;
    assert!(initial.rule_preview.is_empty());
    assert_eq!(initial.config.core(), "concord");
    assert_eq!(initial.installed, [Core::Smart]);
    client.send(Action::View(None))?;
    assert_eq!(initial.config.app["autoStartCore"], true);
    let state = result(&mut rx).await?;
    assert_eq!(state.version.as_deref(), Some("offline-fixture"));
    assert!(!state.standby && !state.mixed_ready && !state.system_proxy);
    assert_eq!(state.config.control["mixed-port"], mixed);
    assert_eq!(state.rule_preview[0].proxy, "DIRECT");
    client.send(Action::View(Some(Page::Custom(0))))?;
    // Only a visible dashboard requesting route widgets reads the selector.
    client.send(Action::View(Some(Page::Overview)))?;
    client.send(Action::Refresh)?;
    client.send(Action::ViewRoutes)?;
    for current in ["A", "B"] {
        if current == "B" {
            client.send(Action::SelectProxy("Fixture".into(), current.into()))?;
        }
        loop {
            match timeout(Duration::from_secs(5), rx.recv()).await? {
                Some(Event::Routes(Some(group))) => {
                    assert_eq!(group.current, current);
                    assert_eq!(group.choices.len(), 3);
                    assert_eq!(group.choices[0].1, Some(12));
                    break;
                }
                Some(Event::Proxies(_)) => anyhow::bail!("unexpected full proxy snapshot"),
                Some(Event::Failure(err) | Event::RefreshFailed(_, err)) => anyhow::bail!(err),
                None => anyhow::bail!("service exited"),
                _ => {}
            }
        }
    }
    client.send(Action::Delay(vec!["B".into()]))?;
    loop {
        match timeout(Duration::from_secs(5), rx.recv()).await? {
            Some(Event::Delay(node, ms)) => {
                assert_eq!((node.as_str(), ms), ("B", 29));
                break;
            }
            Some(Event::Failure(err)) => anyhow::bail!(err),
            None => anyhow::bail!("service exited"),
            _ => {}
        }
    }
    client.send(Action::View(None))?;
    client.send(Action::Refresh)?;
    let file = root.join("profiles").join(format!("{id}.yaml"));
    let runtime = root.join("work/config.yaml");
    let active = fs::read(&runtime)?;
    // The fixture accepts a reload but never brings up a TUN interface.
    let saved_control = fs::read(root.join("mihomo.yaml"))?;
    #[cfg(target_os = "macos")]
    {
        assert!(!state.smart_authorized);
        client.send(Action::Tun(true))?;
        let error = result(&mut rx).await.err().expect("external sidecar");
        assert!(error.to_string().contains("macOS PKG"));
        assert_eq!(fs::read(root.join("mihomo.yaml"))?, saved_control);
        assert_eq!(fs::read(&runtime)?, active);
    }
    client.send(Action::Change(Change::Set(json!({"tun":{"enable":true}}))))?;
    let failure = result(&mut rx)
        .await
        .err()
        .expect("TUN was not activated")
        .to_string();
    #[cfg(not(target_os = "macos"))]
    assert!(failure.contains("已恢复旧配置") && failure.contains("虚拟网卡未启用"));
    #[cfg(target_os = "macos")]
    assert!(failure.contains("macOS PKG"));
    assert_eq!(fs::read(root.join("mihomo.yaml"))?, saved_control);
    assert_eq!(fs::read(&runtime)?, active);
    #[cfg(not(target_os = "macos"))]
    assert_eq!(fs::read(root.join("work/last-accepted.yaml"))?, active);
    #[cfg(target_os = "macos")]
    assert!(!root.join("work/last-accepted.yaml").exists());
    let edit = |tag: &str| {
        Action::Change(Change::Write(Editor {
            document: Document::Profile(id.clone()),
            text: format!(
                "test: {tag}\nrules: ['DOMAIN-SUFFIX,example.org,REJECT', 'MATCH,DIRECT']\n"
            ),
            revision: state.revision,
        }))
    };
    for invalid in ["reject-at-check", "reject-at-reload"] {
        client.send(edit(invalid))?;
        let error = result(&mut rx)
            .await
            .err()
            .expect("rejected edit")
            .to_string();
        if invalid == "reject-at-check" {
            assert!(error.contains("第 4 条规则") && error.contains("地理数据"));
            assert!(!error.contains("fixture-private"));
        }
        assert_eq!(fs::read_to_string(&file)?, original);
        assert_eq!(fs::read(&runtime)?, active);
        client.send(Action::View(Some(Page::Core)))?;
        assert_eq!(result(&mut rx).await?.rule_preview[0].proxy, "DIRECT");
        client.send(Action::View(None))?;
        assert!(!root.join(".pending").exists());
    }
    assert_eq!(fs::read(root.join("work/last-accepted.yaml"))?, active);
    client.send(edit("accepted"))?;
    let changed = result(&mut rx).await?;
    assert_eq!(changed.rule_preview[0].payload, "example.org");
    assert_eq!(changed.rule_preview[0].proxy, "REJECT");
    assert_eq!(fs::read_to_string(root.join("work/proxy-reads"))?, "2");
    assert_eq!(changed.pid, state.pid);
    assert_eq!(changed.revision, state.revision + 1);
    assert!(fs::read_to_string(&file)?.contains("accepted"));
    client.send(edit("stale"))?;
    assert!(
        result(&mut rx)
            .await
            .err()
            .expect("stale write")
            .to_string()
            .contains("编辑期间")
    );

    // A managed source has a different ID from the active aggregate. Its
    // update must go through the same staged reload and rollback as a profile.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/feed", server.local_addr()?);
    let replies = tokio::spawn(async move {
        for name in ["HK-old", "HK-new", "HK-reject-at-reload", "filtered-out"] {
            let (mut socket, _) = server.accept().await?;
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(socket.read_u8().await?);
            }
            assert!(
                String::from_utf8(headers)?
                    .to_lowercase()
                    .contains("user-agent: fixture-agent")
            );
            let body =
                format!("proxies: [{{name: {name}, type: http, server: localhost, port: 9000}}]\n");
            socket.write_all(format!(
                "HTTP/1.1 200 OK\r\nSubscription-Userinfo: download=123; total=456\r\nConnection: close\r\n\r\n{body}"
            ).as_bytes()).await?;
        }
        Ok::<_, anyhow::Error>(())
    });
    client.send(Action::Fetch(
        Kind::Profile,
        json!({
            "name":"provider","url":url,"userAgent":"fixture-agent","autoUpdate":false
        }),
    ))?;
    let fetched = result(&mut rx).await?;
    let remote = fetched.config.items(Kind::Profile).last().unwrap();
    assert_eq!(remote["extra"]["download"], 123);
    let remote_id = string(remote, "id").to_owned();
    let mut provider = Source::new(
        "source".into(),
        Input::Profile {
            id: remote_id.clone(),
        },
    );
    provider.filter = "^HK-".into();
    client.send(Action::Change(Change::Aggregate {
        original: None,
        name: "aggregate".into(),
        sources: vec![provider.clone()],
    }))?;
    let saved = result(&mut rx).await?;
    let aggregate = string(saved.config.items(Kind::Profile).last().unwrap(), "id").to_owned();
    client.send(Action::Change(Change::SelectProfile(aggregate.clone())))?;
    let selected = result(&mut rx).await?;
    let payload = || -> Result<serde_json::Value> {
        Ok(parse(&fs::read_to_string(root.join("work/last-accepted.yaml"))?)?["proxy-providers"]["source"]["payload"][0]["name"].clone())
    };
    assert_eq!(payload()?, "HK-old");
    let refresh = || Action::RefreshItem(Kind::Profile, remote_id.clone());
    client.send(refresh())?;
    let applied = result(&mut rx).await?;
    assert_eq!(applied.config.current(), aggregate);
    assert_eq!(applied.pid, selected.pid);
    assert_eq!(payload()?, "HK-new");
    // Save an edit opened before the download, then reject a second write
    // based on that same stale aggregate even if its name has not changed.
    provider.prefix = "Updated ".into();
    let update = Action::Change(Change::Aggregate {
        original: Some(selected.config.item(Kind::Profile, &aggregate)?.clone()),
        name: "aggregate".into(),
        sources: vec![provider],
    });
    client.send(update.clone())?;
    let edited = result(&mut rx).await?;
    assert_eq!(
        edited.config.item(Kind::Profile, &aggregate)?["sources"][0]["prefix"],
        "Updated "
    );
    assert_eq!(payload()?, "HK-new");
    client.send(update)?;
    assert!(
        result(&mut rx)
            .await
            .err()
            .expect("stale aggregate")
            .to_string()
            .contains("聚合已更改")
    );
    let cached = root.join(format!("profiles/{remote_id}.yaml"));
    let previous = fs::read(&cached)?;
    let working = fs::read(&runtime)?;
    for _ in 0..2 {
        client.send(refresh())?;
        assert!(result(&mut rx).await.is_err());
        assert_eq!(fs::read(&cached)?, previous);
        assert_eq!(fs::read(&runtime)?, working);
        assert!(!root.join(".pending").exists());
        assert_eq!(payload()?, "HK-new");
    }
    timeout(Duration::from_secs(2), replies).await???;
    // Exercise the real wait branch against this test's own stand-in child.
    let crash = |pid: u32| -> Result<()> {
        let status = std::process::Command::new("/bin/kill")
            .args(["-TERM", &pid.to_string()])
            .status()?;
        assert!(status.success());
        Ok(())
    };
    crash(edited.pid.unwrap())?;
    assert!(result(&mut rx).await?.pid.is_none());
    let restarted = result(&mut rx).await?;
    assert_ne!(restarted.pid, edited.pid);
    client.send(Action::View(Some(Page::Proxies)))?;
    loop {
        match timeout(Duration::from_secs(5), rx.recv()).await? {
            Some(Event::Proxies(p)) => {
                assert!(!p.is_preview());
                break;
            }
            Some(Event::Failure(error)) => anyhow::bail!(error),
            None => anyhow::bail!("service exited"),
            _ => {}
        }
    }
    #[cfg(target_os = "macos")]
    {
        // A second unexpected exit must still attempt both recoveries, even
        // if the first exit was less than a minute ago.
        let marker = root.join("work/fail-start-once");
        fs::write(&marker, "")?;
        let start = tokio::time::Instant::now();
        crash(restarted.pid.unwrap())?;
        assert!(result(&mut rx).await?.pid.is_none());
        let retry = result(&mut rx).await?.pid.unwrap();
        assert_ne!(Some(retry), restarted.pid);
        assert!(!marker.exists() && start.elapsed() >= Duration::from_millis(750));
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut preview = false;
        crash(restarted.pid.unwrap())?;
        loop {
            match timeout(Duration::from_secs(5), rx.recv()).await? {
                Some(Event::Proxies(p)) => preview = p.is_preview(),
                Some(Event::Failure(error)) => {
                    assert!(error.contains("暂停自动重启"), "{error}");
                    break;
                }
                None => anyhow::bail!("service exited"),
                _ => {}
            }
        }
        assert!(preview);
        client.send(Action::Start)?;
        assert!(result(&mut rx).await?.pid.is_some());
    }
    client.send(Action::Stop)?;
    let stopped = result(&mut rx).await?;
    assert!(stopped.pid.is_none() && stopped.rule_preview.is_empty());
    client.send(Action::View(Some(Page::Core)))?;
    assert!(result(&mut rx).await?.pid.is_none());
    timeout(Duration::from_secs(3), client.shutdown()).await?;
    let ws = Workspace::open(root.into())?;
    assert_eq!(Catalog::load(&ws)?.core(), "concord");
    Ok(())
}
