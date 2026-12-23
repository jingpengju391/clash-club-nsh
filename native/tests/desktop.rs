//! Native NSH renderer, real event loop and isolated on-disk state.
use clash_club_native::App;
use nsh_core::prelude::{px, size};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use std::{env, fs, path::PathBuf, process::Command, time::Duration};

fn theme_shop(app: &mut Headless) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let plugin = dir.path().join("tidal.theme.js");
    app.on_pick_save_path(Some(plugin.clone()))?;
    app.on_pick_paths(vec![plugin.clone()])?;
    app.press("label:主题商店")?;
    app.wait_for("label:预览主题 日落橘猫")?;
    app.press("label:预览主题 日落橘猫")?;
    app.wait_for("暂无实时流量")?;
    app.wait_for("已停止")?;
    assert!(app.screen().press_target("已停止")?.is_none());
    assert!(!app.shows("label:启动内核"));
    app.wait_for("label:切换虚拟网卡")?;
    app.press("使用主题")?;
    app.wait_for_gone("返回商店", Duration::from_secs(2))?;
    app.wait_for("label:查看全部节点")?;
    app.press("label:主题商店")?;
    app.wait_for("label:保存示例 日落橘猫")?;
    app.press("label:移除主题 日落橘猫")?;
    app.press("移除主题")?;
    app.wait_for_gone("label:移除主题 日落橘猫", Duration::from_secs(2))?;
    app.wait_for("label:保存示例 潮汐")?;
    app.press("label:保存示例 潮汐")?;
    app.wait_for("示例已保存。修改 ID 和名称后，可重新导入预览。")?;
    let source = fs::read_to_string(&plugin).unwrap();
    assert_eq!(source, include_str!("../themes/tidal.theme.js"));
    app.press("导入 JS 插件")?;
    app.wait_for("使用主题")?;
    app.wait_for("返回商店")?;
    app.wait_for("↓  实时下载")?;
    app.wait_for("当前订阅")?;
    app.wait_for("内核管理")?;
    app.press("取消预览")?;
    app.wait_for_gone("↓  实时下载", Duration::from_secs(2))?;
    app.press("label:主题商店")?;
    assert!(!app.shows("label:移除主题 潮汐"));
    app.press("导入 JS 插件")?;
    app.wait_for("使用主题")?;
    app.press("使用主题")?;
    app.wait_for_gone("返回商店", Duration::from_secs(2))?;
    app.press("label:主题商店")?;
    app.wait_for("已安装的主题")?;
    app.wait_for("label:移除主题 潮汐")?;
    fs::write(
        &plugin,
        source
            .replace("1.0.0", "1.1.0")
            .replace(
                "defineTheme({",
                &format!(
                    "defineTheme({{ cover: '{}',",
                    nsh_core::platform::clipboard::data_uri(
                        "image/jpeg",
                        include_bytes!("../assets/sunset-preview.jpg")
                    )
                ),
            )
            .replace("ui.slot('brand')", "ui.text('新导航')")
            .replace("内核管理", "控制内核"),
    )
    .unwrap();
    app.press("导入 JS 插件")?;
    app.wait_for("更新并使用")?;
    app.wait_for("新导航")?;
    app.wait_for("控制内核")?;
    app.press("更新并使用")?;
    app.wait_for_gone("返回商店", Duration::from_secs(2))?;
    app.press("label:主题商店")?;
    app.wait_for("Clash Club · v1.1.0")?;
    fs::write(&plugin, source.replace("apiVersion: 1", "apiVersion: 3")).unwrap();
    app.press("导入 JS 插件")?;
    app.wait_for("仅支持主题 API 版本 1")?;
    assert!(app.shows("Clash Club · v1.1.0"));
    fs::remove_file(plugin).unwrap();
    Ok(())
}

fn restored_theme(app: &mut Headless) -> Result<(), String> {
    app.wait_for("↓  实时下载")?;
    app.wait_for("当前订阅")?;
    app.wait_for("控制内核")?;
    app.press("label:主题商店")?;
    app.wait_for("Clash Club · v1.1.0")?;
    app.press("label:预览主题 经典")?;
    app.press("label:应用设置")?;
    app.press("label:前往主题设置")?;
    app.press("label:选择配色 黑曜脉冲")?;
    app.wait_for("取消预览")?;
    app.press_key("Escape")?;
    app.wait_for_gone("取消预览", Duration::from_secs(2))?;
    app.press("网络概览")?;
    app.wait_for("↓  实时下载")?;
    app.press("label:主题商店")?;
    app.press("label:移除主题 潮汐")?;
    app.press("移除主题")?;
    app.wait_for_gone("label:移除主题 潮汐", Duration::from_secs(2))?;
    app.press("label:应用设置")?;
    app.press("label:前往主题设置")?;
    app.press("label:选择配色 黑曜脉冲")?;
    app.wait_for("橙色等高线")?;
    assert!(!app.shows("取消预览"));
    app.press("label:返回应用设置")?;
    app.press("label:前往主题设置")?;
    app.wait_for("橙色等高线")?;
    app.press("label:主题商店")?;
    Ok(())
}

fn retry_remote_import(app: &mut Headless) -> Result<(), String> {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/test", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let encoded = STANDARD.encode("ss://fixture.invalid:443");
        let profile = r#"{"proxies":[],"rules":["MATCH,DIRECT"]}"#;
        for (status, body, expected_agent) in [
            ("503 Service Unavailable", "", None),
            ("200 OK", encoded.as_str(), None),
            ("200 OK", profile, Some("Mihomo")),
            ("200 OK", profile, Some("Second-Agent")),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut agent = None;
            for line in BufReader::new(&stream).lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.strip_prefix("user-agent: ") {
                    agent = Some(value.to_owned());
                }
            }
            let agent = agent.unwrap();
            if let Some(expected) = expected_agent {
                assert_eq!(agent, expected);
            } else {
                assert!(agent.starts_with("mihomo.party/v"));
            }
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    app.press_key("mod+n")?;
    app.type_text("label:名称", "下载重试")?;
    app.type_text("label:配置地址", &url)?;
    app.press_key("mod+s")?;
    app.wait_for("下载配置失败。服务器返回 HTTP 503")?;
    assert_eq!(
        app.screen().input_field_text("label:名称")?,
        Some("下载重试")
    );
    app.press("保存并检查")?;
    app.wait_for("已下载并保存配置")?;
    app.wait_for_gone("role:dialog", Duration::from_secs(2))?;
    app.press("label:更多操作 下载重试")?;
    app.press("订阅设置")?;
    app.press("label:选择预设")?;
    app.press("label:测试请求标识")?;
    app.press("label:保存")?;
    app.wait_for_gone("role:dialog", Duration::from_secs(2))?;
    app.press("label:更新")?;
    app.wait_for("已更新配置")?;
    server.join().unwrap();
    if !app.shows("删除") {
        app.press("label:更多操作 下载重试")?;
    }
    app.press("删除")?;
    app.wait_for("撤销")?;
    app.press("label:不再撤销")?;
    app.wait_for("还没有订阅")?;
    Ok(())
}

fn user_agent_presets(app: &mut Headless) -> Result<(), String> {
    app.press("label:管理 User-Agent")?;
    app.press("label:FlClash")?;
    app.press("label:新增 User-Agent")?;
    app.type_text("label:预设名称", "测试请求标识")?;
    app.type_text("label:User-Agent", "First-Agent")?;
    app.press("label:保存")?;
    app.wait_for_gone("role:dialog", Duration::from_secs(2))?;
    app.press("label:测试请求标识")?;
    app.press("label:编辑 User-Agent 测试请求标识")?;
    assert_eq!(
        app.screen().input_field_text("label:User-Agent")?,
        Some("First-Agent")
    );
    app.type_text("label:User-Agent", "")?;
    app.press_key("mod+a")?;
    app.type_text("label:User-Agent", "Second-Agent")?;
    app.press("label:保存")?;
    app.wait_for_gone("role:dialog", Duration::from_secs(2))?;
    app.wait_for("Second-Agent")?;
    app.press("label:自动（Clash Party）")?;
    Ok(())
}

#[test]
fn native_desktop() -> Result<(), String> {
    const CHILD: &str = "PARTY_TEST_DESKTOP";
    const RESTART: &str = "PARTY_TEST_RESTORE_THEME";
    if env::var_os(CHILD).is_none() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("mihomo.yaml"),
            "mixed-port: 0\nport: 0\nsocks-port: 0\n",
        )
        .unwrap();
        let mut child = Command::new(env::current_exe().unwrap());
        child
            .args(["--exact", "native_desktop", "--nocapture"])
            .env("CLASH_CLUB_HOME", folder.path())
            .env("CLASH_CLUB_RESOURCES", folder.path().join("empty-assets"))
            .env(CHILD, folder.path())
            .env_remove(RESTART);
        for restart in [false, true] {
            if restart {
                child.env(RESTART, "1");
            }
            let output = child.output().unwrap();
            assert!(
                output.status.success(),
                "restart={restart}\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        assert!(folder.path().join("mihomo.yaml").is_file());
        assert!(folder.path().join("concord.yaml").is_file());
        assert!(folder.path().join("profile.yaml").is_file());
        assert!(!folder.path().join(".pending").exists());
        let ws = clash_club_native::storage::Workspace::open(folder.path().to_owned()).unwrap();
        let cfg = clash_club_native::config::Catalog::load(&ws).unwrap();
        let themes: serde_json::Value =
            serde_json::from_slice(&fs::read(folder.path().join("themes.json")).unwrap()).unwrap();
        assert_eq!(themes["active"], "builtin:obsidian");
        assert_eq!(themes["plugins"], serde_json::json!([]));
        assert_eq!(cfg.app["proxyDisplayOrder"], "delay");
        assert_eq!(cfg.app["proxyDisplayMode"], "simple");
        assert_eq!(cfg.app["hideUnavailableProxies"], true);
        assert_eq!(cfg.app["core"], "concord");
        assert_eq!(cfg.app["enableSmartOverride"], false);
        assert_eq!(cfg.app["userAgentPreset"], "auto");
        assert_eq!(cfg.app["userAgentPresets"][0]["value"], "Second-Agent");
        assert!(!folder.path().join("cores").exists());
        let runtime = cfg.draft().compile(&ws).unwrap();
        let providers = &runtime["proxy-providers"];
        assert_eq!(providers["测试订阅"]["type"], "inline");
        assert_eq!(providers["测试订阅"]["filter"], "Off");
        assert_eq!(providers["测试订阅"]["exclude-filter"], "Expired");
        assert_eq!(
            providers["测试订阅"]["override"]["proxy-name"][0]["target"],
            "本地"
        );
        assert_eq!(providers["其他线路"]["interval"], 3600);
        assert_eq!(
            providers["其他线路"]["url"],
            "https://provider.invalid/feed"
        );
        assert_eq!(
            providers["其他线路"]["override"]["additional-prefix"],
            "[其他线路] "
        );
        assert_eq!(runtime["proxy-groups"][0]["use"][0], "其他线路");
        assert_eq!(runtime["proxy-groups"][0]["use"][1], "测试订阅");
        assert_eq!(
            runtime["rules"],
            serde_json::json!([
                "DOMAIN,local.invalid,REJECT",
                "DOMAIN,global.invalid,DIRECT",
                "MATCH,节点选择"
            ])
        );
        return Ok(());
    }
    let folder = PathBuf::from(env::var_os(CHILD).unwrap());
    assert_eq!(clash_club_native::storage::data_dir().unwrap(), folder);
    assert_eq!(
        clash_club_native::storage::assets().unwrap(),
        folder.join("empty-assets")
    );
    let mut config = EngineConfig::new(Root::of::<App>());
    let restart = env::var_os(RESTART).is_some();
    config.environment.os = if restart {
        nsh_core::platform::Os::Windows
    } else {
        nsh_core::platform::Os::MacOs
    };
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    config.environment.window = size(px(1120.), px(740.));
    config.viewport = config.environment.window;
    let mut app = Headless::start(config).unwrap();
    if restart {
        app.set_viewport(size(px(892.), px(600.)))?;
        restored_theme(&mut app)?;
        return quit(&mut app);
    }
    app.wait_for("添加第一份订阅")?;
    app.wait_for("从旧版导入")?;
    app.wait_for("导入备份")?;
    assert!(app.screen().layout("启动内核")?.is_none());
    app.wait_for("label:切换虚拟网卡")?;
    app.press("label:主题商店")?;
    app.wait_for("label:移除主题 日落橘猫")?;
    app.press("label:移除主题 日落橘猫")?;
    app.press("移除主题")?;
    app.wait_for_gone("label:移除主题 日落橘猫", Duration::from_secs(2))?;
    app.press("网络概览")?;
    app.wait_for("添加第一份订阅")?;
    // This author-defined bottom navigation is not a registered store example.
    let files = tempfile::tempdir().unwrap();
    let script = files.path().join("independent.theme.js");
    fs::write(&script, include_str!("../themes/minimal.theme.js")).unwrap();
    app.on_pick_paths(vec![script])?;
    app.press("label:主题商店")?;
    app.wait_for("导入 JS 插件")?;
    app.press("导入 JS 插件")?;
    app.wait_for("正在预览 · 港湾")?;
    app.wait_for("添加第一份订阅")?;
    let bottom = app.screen().layout("label:代理组")?.unwrap();
    assert!(
        bottom.bounds.origin.y.0 > 570. && !bottom.clipped,
        "{bottom:?}"
    );
    app.press("label:应用设置")?;
    app.wait_for("软件更新")?;
    user_agent_presets(&mut app)?;
    app.press("label:网络概览")?;
    app.press("取消预览")?;
    app.wait_for_gone("正在预览 · 港湾", Duration::from_secs(2))?;
    app.press("添加订阅")?;
    app.wait_for("label:配置地址")?;
    assert!(app.screen().layout("label:Authorization")?.is_none());
    let header = app.screen().layout("label:保存并检查")?.unwrap();
    assert!(!header.clipped && !header.hidden);
    app.press("认证与更新设置")?;
    app.wait_for("label:Authorization")?;
    assert_eq!(app.screen().layout("label:保存并检查")?, Some(header));
    app.press("label:选择预设")?;
    app.press("label:FlClash")?;
    app.wait_for("订阅 User-Agent · FlClash")?;
    app.press("返回")?;
    app.press("订阅管理")?;
    app.wait_for("还没有订阅")?;
    retry_remote_import(&mut app)?;
    app.press("添加订阅")?;
    app.press("本地文件或粘贴")?;
    app.type_text("label:名称", "测试订阅")?;
    app.type_text("label:配置内容", "rules: ['MATCH,DIRECT']")?;
    app.press_key("mod+s")?;
    app.wait_for("节点与规则")?;
    app.wait_for("测试订阅")?;
    app.wait_for_gone("role:dialog", Duration::from_secs(2))?;
    assert!(app.screen().layout("删除")?.is_none());
    assert!(app.screen().layout("编辑")?.is_none());
    app.press("label:更多操作 测试订阅")?;
    app.press("删除")?;
    app.wait_for("还没有订阅")?;
    app.wait_for("撤销")?;
    app.press_key("mod+z")?;
    app.wait_for("已恢复配置和关联关系")?;
    app.wait_for("使用中")?;
    app.wait_for("测试订阅")?;
    app.wait_for("编辑")?;
    app.press("编辑")?;
    app.wait_for("订阅配置")?;
    app.press("返回")?;
    app.press("节点与规则")?;
    app.wait_for("本地订阅 · 测试订阅")?;
    app.press("添加节点")?;
    app.type_text("label:名称", "Offline")?;
    app.type_text("label:类型", "socks5")?;
    app.type_text("label:服务器", "node.invalid")?;
    app.type_text("label:端口", "1080")?;
    app.press("保存条目")?;
    app.wait_for("1    Offline")?;
    app.press("role:dialog >> 代理组")?;
    app.wait_for("添加代理组")?;
    app.press("添加代理组")?;
    app.type_text("label:名称", "Group")?;
    app.type_text("label:代理组成员", "Offline")?;
    app.press("保存条目")?;
    app.wait_for("1    Group")?;
    app.press("role:dialog >> 规则")?;
    app.wait_for("1    MATCH,DIRECT")?;
    app.press("添加规则")?;
    app.type_text("label:匹配内容", "site.invalid")?;
    app.type_text("label:目标", "Group")?;
    app.press("保存条目")?;
    app.wait_for("1    DOMAIN-SUFFIX,site.invalid,Group")?;
    app.wait_for("2    MATCH,DIRECT")?;
    app.press("返回")?;
    app.set_viewport(size(px(892.), px(600.)))?;
    app.press("新建聚合")?;
    app.type_text("label:聚合名称", "测试聚合")?;
    app.press("保存聚合")?;
    app.wait_for("请至少添加一个来源")?;
    let warning = app.screen().layout("role:dialog >> role:alert")?.unwrap();
    assert!(!warning.clipped && !warning.hidden, "{warning:?}");
    assert_eq!(
        app.screen().input_field_text("label:聚合名称")?,
        Some("测试聚合")
    );
    app.press("关闭")?;
    app.press("引用 测试订阅")?;
    app.type_text("label:保留节点", "Off")?;
    app.type_text("label:排除节点", "Expired")?;
    app.type_text("label:改名表达式", "Offline")?;
    app.type_text("label:替换为", "本地")?;
    app.press("添加远程来源")?;
    app.clear("label:来源名称")?;
    app.type_text("label:来源名称", "其他线路")?;
    app.type_text("label:集合地址", "https://provider.invalid/feed")?;
    app.press("上移来源")?;
    app.press("保存聚合")?;
    app.wait_for_gone("role:dialog", Duration::from_secs(2))?;
    app.wait_for("测试聚合")?;
    app.press("关闭")?;
    app.press("使用")?;
    app.wait_for("已切换至「测试聚合」")?;
    app.press("label:更多操作 测试聚合")?;
    app.press("编辑聚合")?;
    app.press("添加远程来源")?;
    app.press("移除来源")?;
    app.press("保存聚合")?;
    app.wait_for_gone("role:dialog", Duration::from_secs(2))?;
    app.wait_for("添加订阅")?;
    app.wait_for("测试聚合")?;
    app.press("覆写")?;
    app.press("label:全局规则")?;
    app.wait_for("role:dialog[规则覆写]")?;
    app.wait_for("text:其余请求")?;
    app.type_text("label:匹配内容", "global.invalid")?;
    app.press("label:添加前置规则")?;
    app.press("role:dialog[规则覆写] >> label:订阅规则")?;
    app.wait_for("text:global.invalid")?;
    app.type_text("label:匹配内容", "local.invalid")?;
    app.press("label:代理目标")?;
    app.press("text:REJECT")?;
    app.press("label:添加前置规则")?;
    app.wait_for("text:local.invalid")?;
    app.press_key("mod+s")?;
    app.wait_for_gone("role:dialog", Duration::from_secs(2))?;
    app.press("添加覆写")?;
    app.press("添加 WireGuard")?;
    app.wait_for("上传二维码")?;
    app.wait_for("粘贴图片或文本")?;
    app.press("手动填写")?;
    app.wait_for("Peer 1")?;
    app.press("添加 Peer")?;
    app.wait_for("Peer 2")?;
    app.press("粘贴配置")?;
    app.wait_for("label:WireGuard 配置")?;
    app.press("返回")?;
    app.press("系统代理开关")?;
    app.wait_for("设置混合端口")?;
    app.wait_for("label:绕过代理的地址")?;
    assert!(!app.shows("label:PAC 脚本"));
    app.type_text("label:绕过代理的地址", "local.invalid")?;
    app.press("PAC")?;
    app.wait_for("label:PAC 脚本")?;
    assert!(!app.shows("label:绕过代理的地址"));
    app.press("手动代理")?;
    app.wait_for("label:绕过代理的地址")?;
    assert_eq!(
        app.screen().input_field_text("label:绕过代理的地址")?,
        Some("local.invalid")
    );
    app.press("设置混合端口")?;
    app.wait_for("监听端口")?;
    app.press("应用设置")?;
    app.wait_for("仅关闭对应代理组的连接")?;
    app.press("label:切换节点时关闭连接")?;
    app.wait_for_gone("仅关闭对应代理组的连接", Duration::from_secs(2))?;
    app.press("label:切换节点时关闭连接")?;
    app.wait_for("仅关闭对应代理组的连接")?;
    for (page, expected) in [
        ("代理组", "订阅预览"),
        ("连接", "内核已停止"),
        ("外部资源", "内核已停止"),
        ("日志", "内核已停止"),
        ("流量统计", "刷新"),
        ("系统代理", "代理开关"),
        ("虚拟网卡", "接口配置"),
        ("DNS", "DNS 覆写"),
        ("域名嗅探", "覆盖目标地址"),
        ("应用设置", "通用"),
        ("内核设置", "监听端口"),
    ] {
        app.press(page)?;
        app.wait_for(expected)?;
    }
    app.wait_for("Concord")?;
    app.press("代理组")?;
    app.press("label:节点显示设置")?;
    app.wait_for("信息模式")?;
    app.press("label:延迟")?;
    app.press("label:简洁信息")?;
    app.press("label:隐藏不可用节点")?;
    app.press_key("Escape")?;
    app.wait_for_gone("信息模式", Duration::from_secs(1))?;
    theme_shop(&mut app)?;
    app.set_viewport(size(px(892.), px(600.)))?;
    app.press("网络概览")?;
    app.wait_for("当前订阅")?;
    app.press_window_close("main")?;
    assert!(!app.quit());
    app.reopen()?;
    app.wait_for("当前订阅")?;
    quit(&mut app)
}

fn quit(app: &mut Headless) -> Result<(), String> {
    app.quit_request()?;
    for _ in 0..50 {
        if app.quit() {
            return Ok(());
        }
        app.wait(Duration::from_millis(20))?;
    }
    Err("app did not shut down".into())
}
