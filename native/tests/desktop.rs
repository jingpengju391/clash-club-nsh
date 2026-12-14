//! Native NSH renderer, real event loop and isolated on-disk state.
use clash_party_native::App;
use nsh_core::prelude::{px, size};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use std::{env, fs, process::Command, time::Duration};

#[test]
fn native_desktop() -> Result<(), String> {
    const CHILD: &str = "PARTY_TEST_DESKTOP";
    if env::var_os(CHILD).is_none() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("mihomo.yaml"),
            "mixed-port: 0\nport: 0\nsocks-port: 0\n",
        )
        .unwrap();
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "native_desktop", "--nocapture"])
            .env("CLASH_PARTY_HOME", folder.path())
            .env("CLASH_PARTY_RESOURCES", folder.path().join("empty-assets"))
            .env(CHILD, folder.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(folder.path().join("profile.yaml").is_file());
        assert!(!folder.path().join(".pending").exists());
        let ws = clash_party_native::storage::Workspace::open(folder.path().to_owned()).unwrap();
        let cfg = clash_party_native::config::Catalog::load(&ws).unwrap();
        assert_eq!(cfg.app["proxyDisplayOrder"], "delay");
        assert_eq!(cfg.app["proxyDisplayMode"], "simple");
        assert_eq!(cfg.app["hideUnavailableProxies"], true);
        assert_eq!(cfg.app["core"], "mihomo-smart");
        assert_eq!(cfg.app["enableSmartOverride"], false);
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
        return Ok(());
    }
    assert_eq!(env::var_os(CHILD), env::var_os("CLASH_PARTY_HOME"));
    let mut config = EngineConfig::new(Root::of::<App>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    config.environment.window = size(px(1120.), px(740.));
    let mut app = Headless::start(config).unwrap();
    app.wait_for("实时流量")?;
    app.press("启动内核")?;
    app.wait_for("请先添加并选中订阅，再启动内核")?;
    app.press("关闭")?;
    app.press("订阅管理")?;
    app.wait_for("还没有订阅")?;
    app.press("添加订阅")?;
    app.press("本地文件或粘贴")?;
    app.type_text("label:名称", "测试订阅")?;
    app.type_text("label:配置内容", "rules: ['MATCH,DIRECT']")?;
    app.press("保存并检查")?;
    app.wait_for("编辑")?;
    app.wait_for("测试订阅")?;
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
    app.press("代理组")?;
    app.wait_for("添加代理组")?;
    app.press("添加代理组")?;
    app.type_text("label:名称", "Group")?;
    app.type_text("label:代理组成员", "Offline")?;
    app.press("保存条目")?;
    app.wait_for("1    Group")?;
    app.press("规则")?;
    app.wait_for("1    MATCH,DIRECT")?;
    app.press("添加规则")?;
    app.type_text("label:匹配内容", "site.invalid")?;
    app.type_text("label:目标", "Group")?;
    app.press("保存条目")?;
    app.wait_for("1    DOMAIN-SUFFIX,site.invalid,Group")?;
    app.wait_for("2    MATCH,DIRECT")?;
    app.press("返回")?;
    app.press("新建聚合")?;
    app.type_text("label:聚合名称", "测试聚合")?;
    app.press("保存聚合")?;
    app.wait_for("请至少添加一个来源")?;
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
    app.wait_for("测试聚合")?;
    app.wait_for("编辑聚合")?;
    app.press("关闭")?;
    app.press("使用")?;
    app.wait_for("已保存")?;
    app.press("编辑聚合")?;
    app.press("添加远程来源")?;
    app.press("移除来源")?;
    app.press("保存聚合")?;
    app.wait_for("添加订阅")?;
    app.wait_for("测试聚合")?;
    app.press("覆写")?;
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
    for (page, expected) in [
        ("代理组", "请从右上角启动内核，或先在订阅管理中选择配置。"),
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
    app.wait_for("Smart")?;
    app.wait_for("label:下载稳定版")?;
    app.wait_for("label:导入稳定版")?;
    app.wait_for("label:下载Alpha")?;
    app.wait_for("label:导入Alpha")?;
    app.press("代理组")?;
    app.press("label:节点显示设置")?;
    app.wait_for("信息模式")?;
    app.press("label:延迟")?;
    app.press("label:简洁信息")?;
    app.press("label:隐藏不可用节点")?;
    app.press_key("Escape")?;
    app.wait_for_gone("信息模式", Duration::from_secs(1))?;
    app.set_viewport(size(px(892.), px(600.)))?;
    app.press("网络概览")?;
    app.wait_for("管理订阅")?;
    app.press_window_close("main")?;
    assert!(!app.quit());
    app.reopen()?;
    app.wait_for("管理订阅")?;
    app.quit_request()?;
    for _ in 0..50 {
        if app.quit() {
            return Ok(());
        }
        app.wait(Duration::from_millis(20))?;
    }
    Err("app did not shut down".into())
}
