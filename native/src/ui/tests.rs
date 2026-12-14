use super::*;
use crate::{
    engine::{
        api::{Connection, Connections, Metadata, Proxies, Proxy, Rule},
        events::{Event, Log, Provider, Status},
    },
    storage::Workspace,
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use std::sync::Arc;

// Use the same sidebar and pages as the app, without starting any service.
#[component]
fn RunningFixture() -> impl IntoElement {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path().into()).unwrap();
    let s = State::new();
    let mut d = Catalog::load(&ws).unwrap().draft();
    d.add(
        Kind::Profile,
        json!({"name":"Offline"}),
        "rules: ['MATCH,DIRECT']".into(),
    )
    .unwrap();
    s.receive(Event::Ready(Status {
        config: Arc::new(d.catalog),
        installed: vec![crate::config::core::Core::Smart],
        installing: None,
        version: Some("fixture".into()),
        pid: Some(1),
        system_proxy: false,
        dns_guarded: false,
        root: ws.root.clone(),
        revision: 1,
    }));
    effect(move || match s.page.get() {
        Page::Proxies => {
            let mut groups = Proxies::default();
            groups.proxies.insert(
                "Test group".into(),
                Proxy {
                    kind: "Selector".into(),
                    all: vec!["Example A".into(), "Example B".into()],
                    now: "Example A".into(),
                    ..Default::default()
                },
            );
            for member in ["Example A", "Example B"] {
                groups.proxies.insert(
                    member.into(),
                    Proxy {
                        kind: "Direct".into(),
                        ..Default::default()
                    },
                );
            }
            s.receive(Event::Proxies(Arc::new(groups)));
        }
        Page::Connections => {
            let data = Connections {
                connections: (0..5_000)
                    .map(|n| Connection {
                        id: n.to_string(),
                        metadata: Metadata {
                            host: format!("site-{n}.invalid"),
                            destination_port: "443".into(),
                            process: "Fixture".into(),
                            ..Default::default()
                        },
                        start: format!("2026-01-01T00:00:00.{n:04}Z"),
                        download: n * 100,
                        upload: n,
                        chains: vec!["DIRECT".into()],
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            s.receive(Event::Connections(Arc::new(data)));
        }
        Page::Rules => {
            let rule:Rule=serde_json::from_value(json!({"type":"Domain","index":37,"payload":"offline.invalid","proxy":"DIRECT","extra":{"disabled":true}})).unwrap();
            assert!(rule.is_disabled());
            s.receive(Event::Rules(Arc::new(vec![rule])))
        }
        Page::Logs => s.receive(Event::Log(Log {
            level: "info".into(),
            time: "15:32".into(),
            text: "Offline log entry".into(),
        })),
        Page::Providers => s.receive(Event::Providers(Arc::new(vec![
            Provider {
                name: "LocalProvider".into(),
                kind: "rules".into(),
                driver: "File".into(),
                count: 12,
                ..Default::default()
            },
            Provider {
                name: "Included".into(),
                kind: "proxies".into(),
                driver: "Inline".into(),
                count: 5,
                ..Default::default()
            },
        ]))),
        _ => {}
    });
    crate::window(s)
}

#[test]
fn native_lists_filter_pause_and_clear() -> Result<(), String> {
    let mut config = EngineConfig::new(Root::of::<RunningFixture>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    config.environment.window = size(px(1120.), px(740.));
    let mut app = Headless::start(config).unwrap();
    app.wait_for("停止内核")?;
    app.press("代理组")?;
    app.wait_for("Example B")?;
    app.press("连接")?;
    app.wait_for("5000 条连接")?;
    app.wait_for("site-4999.invalid:443")?;
    assert!(
        app.screen().texts().len() < 400,
        "connection list must stay virtualized"
    );
    app.press("暂停")?;
    app.wait_for("继续")?;
    app.type_text("label:筛选", "site-1782.")?;
    app.wait_for("1 条连接")?;
    app.wait_for("site-1782.invalid:443")?;
    app.press("清除")?;
    app.wait_for("5000 条连接")?;
    app.press("label:路由规则")?;
    app.wait_for("offline.invalid")?;
    app.wait_for("已关闭")?;
    app.press("外部资源")?;
    app.wait_for("LocalProvider")?;
    app.wait_for("更新")?;
    app.press("管理订阅")?;
    app.wait_for("新建聚合")?;
    app.press("日志")?;
    app.wait_for("Offline log entry")?;
    app.press("清空")?;
    app.wait_for("暂无日志")?;
    Ok(())
}
