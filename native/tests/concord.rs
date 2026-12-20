//! Uses an isolated, loopback core and no real subscriptions. Run with
//! cargo test --test concord -- --ignored when the sidecars are available.
use anyhow::Result;
use clash_party_native::{
    config::{Catalog, Kind},
    engine::{
        api::{Connections, Speed},
        process::{CoreFiles, Process},
    },
    storage::{Workspace, assets},
};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
#[ignore = "requires the prepared Concord sidecar"]
async fn private_ipc_change_reload_and_shutdown() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().to_owned())?;
    let mut draft = Catalog::load(&ws)?.draft();
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let mixed_port = listener.local_addr()?.port();
    drop(listener);
    draft.catalog.control["mixed-port"] = json!(mixed_port);
    for key in ["port", "socks-port"] {
        draft.catalog.control[key] = json!(0)
    }
    draft.add(Kind::Profile,json!({"name":"isolated"}),"proxies: []\nproxy-groups:\n  - name: '测试 / A'\n    type: select\n    proxies: [DIRECT, REJECT]\nrules: ['MATCH,DIRECT']\n".into())?;
    let files = CoreFiles::locate(&ws, &assets()?, &draft.catalog)?;
    let text = files.check(&draft.compile(&ws)?).await?;
    files.write_config(&text)?;
    let mut core = Process::start(files).await?;
    {
        let api = &core.api;
        assert!(!api.version().await?.is_empty());
        assert_eq!(
            api.get::<serde_json::Value>("/configs").await?["mixed-port"],
            mixed_port
        );
        let groups = api.proxies().await?;
        assert!(groups.groups().contains(&"测试 / A".to_string()));
        api.select("测试 / A", "REJECT").await?;
        assert_eq!(api.proxies().await?.proxies["测试 / A"].now, "REJECT");
        api.patch(json!({"mode":"global"})).await?;
        assert_eq!(
            api.get::<serde_json::Value>("/configs").await?["mode"],
            "global"
        );
    }
    core.reload().await?;
    assert_eq!(core.api.proxies().await?.proxies["测试 / A"].now, "REJECT");
    let files = core.files.clone();
    core.stop().await?;
    let core = Process::start(files).await?;
    assert_eq!(core.api.proxies().await?.proxies["测试 / A"].now, "REJECT");
    let api = &core.api;
    assert_eq!(
        api.get::<serde_json::Value>("/configs").await?["mode"],
        "rule"
    );
    assert_eq!(
        api.get::<serde_json::Value>("/configs").await?["mixed-port"],
        mixed_port
    );
    let mut stream = api.stream("/connections?interval=250").await?;
    let snapshot =
        tokio::time::timeout(Duration::from_secs(4), stream.read::<Connections>()).await??;
    assert!(snapshot.connections.is_empty());
    let mut speed = api.stream("/traffic").await?;
    tokio::time::timeout(Duration::from_secs(4), speed.read::<Speed>()).await??;
    assert!(
        core.files
            .check(&json!({"rules":["MATCH,unknown-destination"]}))
            .await
            .is_err()
    );
    let old = core.api.clone();
    core.stop().await?;
    assert!(old.version().await.is_err());
    let mut other = draft.catalog.clone();
    other.profiles["current"] = json!("other");
    let other = CoreFiles::locate(&ws, &assets()?, &other)?;
    let other = Process::start(other).await?;
    assert_eq!(other.api.proxies().await?.proxies["测试 / A"].now, "DIRECT");
    other.stop().await?;
    let files = CoreFiles::locate(&ws, &assets()?, &draft.catalog)?;
    let mut cfg = draft.compile(&ws)?;
    cfg["proxy-groups"][0]["proxies"] = json!(["DIRECT"]);
    files.write_config(&files.check(&cfg).await?)?;
    let core = Process::start(files).await?;
    assert_eq!(core.api.proxies().await?.proxies["测试 / A"].now, "DIRECT");
    core.stop().await?;
    Ok(())
}
