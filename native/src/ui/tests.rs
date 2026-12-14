use super::*;
use crate::{
    engine::{
        api::{Connection, Connections, Delay, Metadata, Proxies, Proxy, Rule},
        events::{Event, Log, Provider, Status},
    },
    storage::Workspace,
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use std::{sync::Arc, time::Duration};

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
                    all: [
                        "Example A",
                        "Example B",
                        "Example C",
                        "Example D",
                        "Example E",
                        "Example F",
                    ]
                    .map(str::to_owned)
                    .into(),
                    now: "Example A".into(),
                    ..Default::default()
                },
            );
            groups.proxies.insert(
                "Video".into(),
                Proxy {
                    kind: "Fallback".into(),
                    now: "Example B".into(),
                    all: vec!["Example B".into(), "Example A".into()],
                    ..Default::default()
                },
            );
            groups.proxies.insert(
                "Private".into(),
                Proxy {
                    kind: "Selector".into(),
                    now: "Endpoint 4921".into(),
                    all: (0..5000).map(|i| format!("Endpoint {i}")).collect(),
                    hidden: true,
                    ..Default::default()
                },
            );
            for (member, ms) in [("Example A", 78), ("Example B", 43), ("Example C", 0)] {
                groups.proxies.insert(
                    member.into(),
                    Proxy {
                        kind: "AnyTLS".into(),
                        udp: true,
                        history: vec![Delay { delay: ms }],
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

fn fixture(width: f32, height: f32) -> Headless {
    let mut config = EngineConfig::new(Root::of::<RunningFixture>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    config.environment.window = size(px(width), px(height));
    config.viewport = config.environment.window;
    Headless::start(config).unwrap()
}

#[test]
fn app_updates_are_available_in_settings() -> Result<(), String> {
    let mut app = fixture(1120., 900.);
    app.wait_for("停止内核")?;
    app.press("label:应用设置")?;
    app.wait_for("软件更新")?;
    app.wait_for("启动时检查更新")?;
    app.wait_for("GitHub 发布页")?;
    app.press("检查更新")?;
    app.wait_for("后台服务没有启动")?;
    Ok(())
}

#[component]
fn UpdateFixture() -> impl IntoElement {
    use crate::engine::update::State as Update;
    let s = State::new();
    s.page.set(Page::Settings);
    s.receive(Event::AppUpdate(Update::Downloading(35)));
    view()
        .child(button("模拟下载完成", move || {
            s.receive(Event::AppUpdate(Update::Ready("v3.1.0".into())));
        }))
        .child(button("模拟安装完成", move || {
            s.receive(Event::RestartApp)
        }))
        .child(dynamic(move || {
            if let Some(panel) = s.panel.get() {
                forms::panel(s, panel)
            } else {
                settings::updates(s)
            }
        }))
}

#[test]
fn ready_update_waits_for_confirmation_and_can_be_dismissed() -> Result<(), String> {
    let mut app = Headless::start(EngineConfig::new(Root::of::<UpdateFixture>())).unwrap();
    app.wait_for("取消更新")?;
    app.wait_for("正在下载更新  35%")?;
    app.press("模拟下载完成")?;
    app.press("安装并重启")?;
    app.wait_for("安装 v3.1.0 并重启")?;
    app.wait_for("确认安装并重启")?;
    app.press("返回")?;
    app.wait_for("丢弃更新")?;
    let restart = nsh_core::Command::Desktop(Box::new(nsh_core::desktop::DesktopCommand::Restart));
    assert!(!app.screen().sent(&restart));
    app.press("模拟安装完成")?;
    app.wait_until("请求重启应用", Duration::from_secs(1), |screen| {
        screen.sent(&restart)
    })?;
    Ok(())
}

#[test]
fn proxy_grid_uses_available_width() -> Result<(), String> {
    for (w, h, cols) in [
        (892., 600., 2),
        (1120., 740., 3),
        (1360., 820., 4),
        (1600., 950., 5),
    ] {
        let mut app = fixture(w, h);
        app.wait_for("停止内核")?;
        app.set_viewport(size(px(w), px(h)))?;
        app.press("代理组")?;
        app.wait_for("Example F")?;
        let mut cells = vec![];
        for name in 'A'..='F' {
            let cell = app
                .screen()
                .layout(&format!("label:选择 Test group · Example {name}"))?
                .unwrap();
            assert!(!cell.clipped && !cell.hidden, "{w} {name} {cell:?}");
            cells.push(cell.bounds);
        }
        let first = cells[0];
        assert!(first.size.width.0 >= 180., "{first:?}");
        assert_eq!(cells[cols - 1].origin.y, first.origin.y, "{w} {cells:?}");
        assert!(cells[cols].origin.y > first.origin.y, "{w} {cells:?}");
        assert_eq!(cells[cols].origin.x, first.origin.x);
        assert_eq!(cells[cols].size.width, first.size.width);
        let test = app
            .screen()
            .layout("label:测速 Test group · Example A")?
            .unwrap()
            .bounds;
        assert!(
            test.origin.x > first.origin.x
                && test.origin.x.0 + test.size.width.0 <= first.origin.x.0 + first.size.width.0
        );
    }
    Ok(())
}

#[test]
fn proxy_grid_can_expand_search_locate_and_show_hidden() -> Result<(), String> {
    let mut app = fixture(1120., 740.);
    app.wait_for("停止内核")?;
    app.wait_for("代理组与节点")?;
    app.wait_for("超时")?;
    app.wait_for("78")?;
    app.wait_for("测试")?;
    app.press("label:展开 Video")?;
    app.wait_for("label:选择 Video · Example B")?;
    app.wait_for("label:选择 Test group · Example A")?;
    app.press("label:搜索 Test group")?;
    app.type_text("label:搜索代理节点", "example a")?;
    app.wait_for_gone("label:选择 Test group · Example B", Duration::from_secs(1))?;
    app.wait_for("label:选择 Video · Example B")?;
    app.press("关闭节点搜索")?;
    app.wait_for("label:选择 Test group · Example B")?;
    app.press("label:折叠 Test group")?;
    app.wait_for_gone("label:选择 Test group · Example B", Duration::from_secs(1))?;
    app.press("label:定位当前节点 Test group")?;
    app.wait_for("label:选择 Test group · Example A")?;
    assert!(app.screen().layout("label:展开 Private")?.is_none());
    app.press("label:节点显示设置")?;
    app.wait_for("信息模式")?;
    app.press("显示隐藏代理组")?;
    app.wait_for("label:展开 Private")?;
    app.press_key("Escape")?;
    app.press("label:定位当前节点 Private")?;
    app.wait_for("label:选择 Private · Endpoint 4921")?;
    assert!(
        app.screen().texts().len() < 500,
        "grid must stay virtualized"
    );
    Ok(())
}

#[test]
fn sidebar_actions_keep_the_title_in_place() -> Result<(), String> {
    let mut app = fixture(1120., 740.);
    app.wait_for("代理组与节点")?;
    let title = app.screen().layout("代理组与节点")?.unwrap();
    // This fixture has no client. The nested switch should report that
    // error in place, without opening the surrounding card's settings.
    app.press("label:系统代理开关")?;
    app.wait_for("后台服务没有启动")?;
    assert_eq!(app.screen().layout("代理组与节点")?, Some(title));
    app.press("关闭")?;
    app.press("label:系统代理")?;
    app.wait_for("代理开关")?;
    app.press("label:订阅聚合")?;
    app.wait_for("保存聚合")?;
    app.press("返回")?;
    app.wait_for("添加订阅")?;
    Ok(())
}

#[test]
fn native_lists_filter_pause_and_clear() -> Result<(), String> {
    let mut app = fixture(1120., 740.);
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
