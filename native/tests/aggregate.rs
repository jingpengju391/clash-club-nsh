//! Standalone aggregate profiles, migration and Concord's provider contract.
use anyhow::Result;
use clash_party_native::{
    config::{
        Catalog, Document, Draft, Kind,
        aggregate::{self, GROUP, Input, Source},
        backup, parse, subscription, yaml,
    },
    engine::process::CoreFiles,
    storage::{Workspace, assets},
};
use serde_json::{Value, json};
use std::{io::Cursor, slice};
use zip::ZipArchive;

const HEADER: &str = "offline-fixture-only";
const YAML: &str = "
proxies:
  - {name: HK-01, type: http, server: 127.0.0.1, port: 18081}
  - {name: Expired, type: http, server: 127.0.0.1, port: 18082}
proxy-groups: [{name: unused, type: select, proxies: [HK-01]}]
rules: ['MATCH,unused']
";

fn managed(name: &str, id: &str) -> Source {
    Source::new(name.into(), Input::Profile { id: id.into() })
}

fn direct() -> Source {
    Source::new(
        "独立".into(),
        Input::Http {
            url: "https://provider.invalid/nodes".into(),
            minutes: 30,
        },
    )
}

fn fixture(ws: &Workspace) -> Result<(Draft, String, String)> {
    let mut draft = Catalog::load(ws)?.draft();
    let id = draft.add(
        Kind::Profile,
        json!({
            "name":"订阅 A", "type":"remote", "url":"https://managed.invalid/config",
            "autoUpdate":true, "interval":100, "authToken":HEADER,
        }),
        YAML.into(),
    )?;
    let second = draft.add(
        Kind::Profile,
        json!({"name":"本地"}),
        YAML.replace("HK-01", "JP-02"),
    )?;
    let mut one = managed("香港", &id);
    one.filter = "(?i)^hk".into();
    one.exclude_filter = "Expired".into();
    one.pattern = "^HK-(.*)$".into();
    one.replacement = "香港 $1".into();
    one.suffix = " | A".into();
    let aid = draft.save_aggregate(ws, None, "合并", &[one, managed("日本", &second), direct()])?;
    assert_eq!(draft.catalog.current(), id);
    draft.catalog.profiles["current"] = json!(aid);
    Ok((draft, id, aid))
}

#[test]
fn ordinary_provider_profile_preserves_its_own_groups_and_rules() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().into())?;
    let mut draft = Catalog::load(&ws)?.draft();
    let profile = "
proxy-providers:
  upstream: {type: http, url: https://provider.invalid/nodes, interval: 7200}
proxy-groups: [{name: Auto, type: select, use: [upstream]}]
rules: ['MATCH,Auto']
";
    let id = draft.add(Kind::Profile, json!({"name":"完整配置"}), profile.into())?;
    let expected = parse(profile)?;
    let actual = draft.compile(&ws)?;
    for field in ["proxy-providers", "proxy-groups", "rules"] {
        assert_eq!(actual[field], expected[field]);
    }
    // Nested providers cannot be mistaken for a profile with inline nodes.
    assert!(
        draft
            .save_aggregate(&ws, None, "组合", &[managed("A", &id)])
            .is_err()
    );
    let doc = Document::Profile(id);
    for invalid in ["proxy-providers: []", "rule-providers: broken"] {
        assert!(draft.edit(&doc, invalid.into()).is_err());
    }
    assert_eq!(draft.compile(&ws)?, actual);
    Ok(())
}

#[test]
fn mixed_sources_remain_independent_and_follow_updates() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().into())?;
    let (mut d, id, aid) = fixture(&ws)?;
    let result = d.compile(&ws)?;
    let providers = &result["proxy-providers"];
    let a = &providers["香港"];
    assert_eq!(a["type"], "inline");
    assert_eq!(a["payload"], parse(YAML)?["proxies"]);
    assert_eq!(a["filter"], "(?i)^hk");
    assert_eq!(a["exclude-filter"], "Expired");
    assert_eq!(
        a["override"]["proxy-name"],
        json!([{"pattern":"^HK-(.*)$","target":"香港 $1"}])
    );
    assert_eq!(a["override"]["additional-prefix"], "[香港] ");
    assert_eq!(a["override"]["additional-suffix"], " | A");
    assert_eq!(providers["独立"]["type"], "http");
    assert_eq!(providers["独立"]["interval"], 1800);
    assert!(providers["独立"].get("path").is_none());
    assert_eq!(
        result["proxy-groups"],
        json!([{"name":GROUP,"type":"select","use":["香港","日本","独立"]}])
    );
    assert_eq!(result["rules"], json!(["MATCH,节点选择"]));
    let text = yaml(&result)?;
    assert!(!text.contains("managed.invalid") && !text.contains(HEADER));
    let source = Document::Profile(id.clone());
    let path = d.catalog.path(&source)?;
    assert_eq!(d.file(&ws, &path)?.as_deref(), Some(YAML));
    d.catalog.item_mut(Kind::Profile, &id)?["name"] = json!("更名");
    d.edit(&source, YAML.replace("HK-01", "HK-08"))?;
    assert_eq!(
        d.compile(&ws)?["proxy-providers"]["香港"]["payload"][0]["name"],
        "HK-08"
    );
    assert!(d.remove(Kind::Profile, &id).is_err());
    assert!(
        d.edit(&Document::Profile(aid.clone()), YAML.into())
            .is_err()
    );
    let ov = d.add(
        Kind::Override,
        json!({"name":"test","ext":"yaml"}),
        "ipv6: false\n+rules: ['DOMAIN,test.invalid,DIRECT']".into(),
    )?;
    d.attach(&ov, &aid, true)?;
    d.edit(
        &Document::Rules(aid.clone()),
        "prepend: ['DOMAIN,local.invalid,DIRECT']".into(),
    )?;
    let mut list = aggregate::sources(d.catalog.item(Kind::Profile, &aid)?)?;
    list.swap(0, 2);
    d.save_aggregate(&ws, Some(&aid), "编辑", &list)?;
    let edited = d.compile(&ws)?;
    assert_eq!(
        edited["proxy-groups"][0]["use"],
        json!(["独立", "日本", "香港"])
    );
    assert_eq!(
        edited["rules"],
        json!([
            "DOMAIN,local.invalid,DIRECT",
            "DOMAIN,test.invalid,DIRECT",
            "MATCH,节点选择"
        ])
    );
    d.remove(Kind::Profile, &aid)?;
    assert_eq!(d.catalog.current(), id);
    d.remove(Kind::Profile, &id)?;
    Ok(())
}

#[test]
fn invalid_sources_cannot_replace_saved_configuration() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().into())?;
    let (mut d, id, aid) = fixture(&ws)?;
    let saved = d.catalog.profiles.clone();
    let mut invalid = vec![
        vec![],
        vec![managed("缺失", "missing")],
        vec![managed("嵌套", &aid)],
        vec![managed("相同", &id), managed("相同", &id)],
        vec![managed("同源", &id), managed("重复", &id)],
        vec![managed("独立", &id), direct()],
        vec![direct(), Source::new("重复".into(), direct().input)],
    ];
    for (url, minutes) in [
        ("file:///private", 30),
        ("https://example.invalid/x", 0),
        ("https://example.invalid/", 35792),
    ] {
        invalid.push(vec![Source::new(
            "地址".into(),
            Input::Http {
                url: url.into(),
                minutes,
            },
        )]);
    }
    let mut source = managed("A", &id);
    source.filter = "[".into();
    invalid.push(vec![source.clone()]);
    source.filter = "no-match".into();
    invalid.push(vec![source.clone()]);
    source.filter.clear();
    source.exclude_filter = ".*".into();
    invalid.push(vec![source.clone()]);
    source.exclude_filter.clear();
    source.pattern = "(".into();
    invalid.push(vec![source.clone()]);
    source.pattern.clear();
    source.replacement = "target".into();
    invalid.push(vec![source]);
    for list in invalid {
        assert!(
            d.save_aggregate(&ws, Some(&aid), "不可写入", &list)
                .is_err()
        );
        assert_eq!(d.catalog.profiles, saved);
    }
    let mut corrupt = d.clone();
    corrupt.catalog.item_mut(Kind::Profile, &aid)?["sources"][0]["input"]["id"] = json!(aid);
    assert!(corrupt.catalog.validate().is_err());
    Ok(())
}

#[test]
fn virtual_profile_roundtrips_in_directory_and_zip() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().into())?;
    let old = Catalog::load(&ws)?;
    let (mut d, _, aid) = fixture(&ws)?;
    d.edit(
        &Document::Rules(aid.clone()),
        "prepend: ['DOMAIN,example.invalid,DIRECT']".into(),
    )?;
    d.save_indices(&old)?;
    ws.stage(&d.changes)?.commit()?;
    let c = Catalog::load(&ws)?;
    let expected = c.draft().compile(&ws)?;
    let data = backup::export(&ws, &c)?;
    let mut zip = ZipArchive::new(Cursor::new(&data))?;
    assert!(zip.by_name(&format!("profiles/{aid}.yaml")).is_err());
    assert!(zip.by_name(&format!("rules/{aid}.yaml")).is_ok());
    assert_eq!(
        parse(&c.read(&ws, &Document::Profile(aid.clone()))?)?["rules"],
        json!(["MATCH,节点选择"])
    );
    for from_zip in [false, true] {
        let dir = tempfile::tempdir()?;
        let target = Workspace::open(dir.path().into())?;
        let draft = if from_zip {
            backup::import_zip(&data, &old)?
        } else {
            backup::import_dir(tmp.path(), &old)?
        };
        target.stage(&draft.changes)?.commit()?;
        let restored = Catalog::load(&target)?;
        assert_eq!(restored.current(), aid);
        assert_eq!(restored.draft().compile(&target)?, expected);
    }
    Ok(())
}

#[test]
fn encrypted_source_is_only_expanded_in_the_runtime_config() -> Result<()> {
    use age::secrecy::ExposeSecret;
    use std::io::Read;

    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().into())?;
    let old = Catalog::load(&ws)?;
    let mut draft = old.draft();
    let identity = age::pq::Identity::generate();
    let encrypted = age::encrypt_and_armor(&identity.to_public(), YAML.as_bytes())?;
    let id = draft.add(
        Kind::Profile,
        json!({"name":"加密", "ageSecretKey":identity.to_string().expose_secret()}),
        encrypted.clone(),
    )?;
    let aggregate = draft.save_aggregate(&ws, None, "合集", &[managed("来源", &id)])?;
    draft.catalog.profiles["current"] = json!(aggregate);
    draft.save_indices(&old)?;
    ws.stage(&draft.changes)?.commit()?;
    let saved = Catalog::load(&ws)?;
    let compiled = saved.draft().compile(&ws)?;
    assert_eq!(
        compiled["proxy-providers"]["来源"]["payload"][0]["name"],
        "HK-01"
    );
    assert!(!yaml(&compiled)?.contains("AGE-SECRET-KEY"));
    assert_eq!(saved.read(&ws, &Document::Profile(id))?, encrypted);
    let mut zip = ZipArchive::new(Cursor::new(backup::export(&ws, &saved)?))?;
    for i in 0..zip.len() {
        let mut text = String::new();
        zip.by_index(i)?.read_to_string(&mut text)?;
        assert!(!text.contains("HK-01"));
    }
    Ok(())
}

#[test]
fn old_internal_downloads_become_snapshots_without_touching_service_data() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().into())?;
    let old = Catalog::load(&ws)?;
    let mut d = old.draft();
    let id = d.add(
        Kind::Profile,
        json!({
            "name":"旧组合","url":"/download/collection/a","substore":true,
            "type":"remote","autoUpdate":true,"interval":10
        }),
        YAML.into(),
    )?;
    let external = d.add(
        Kind::Profile,
        json!({
            "name":"独立地址","url":"https://provider.invalid/download/list","substore":false,
            "type":"remote","autoUpdate":true,"interval":10
        }),
        YAML.into(),
    )?;
    d.catalog.app["subStoreKeepAlive"] = json!(true);
    d.catalog.app["customSubStoreUrl"] = json!("https://old.invalid");
    d.changes
        .insert("substore/sub-store.json".into(), Some("not parsed".into()));
    d.save_indices(&old)?;
    ws.stage(&d.changes)?.commit()?;
    let loaded = Catalog::load(&ws)?;
    let imported = backup::import_dir(tmp.path(), &old)?;
    for c in [&loaded, &imported.catalog] {
        let local = c.item(Kind::Profile, &id)?;
        assert_eq!(local["type"], "local");
        assert!(local.get("url").is_none());
        assert!(subscription::schedule(local).is_none());
        assert!(subscription::schedule(c.item(Kind::Profile, &external)?).is_some());
        assert_eq!(c.draft().compile(&ws)?["proxies"], parse(YAML)?["proxies"]);
        assert!(c.app.get("customSubStoreUrl").is_none());
        assert!(c.app.get("subStoreKeepAlive").is_none());
    }
    let data = backup::export(&ws, &loaded)?;
    let mut zip = ZipArchive::new(Cursor::new(&data))?;
    assert!(zip.by_name("substore/sub-store.json").is_err());
    assert_eq!(
        ws.read("substore/sub-store.json")?.as_deref(),
        Some("not parsed")
    );
    Ok(())
}

#[test]
fn remote_only_aggregate_is_selectable_without_cached_profile_or_download() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().into())?;
    let mut d = Catalog::load(&ws)?.draft();
    let src = direct();
    let id = d.save_aggregate(&ws, None, "新建", slice::from_ref(&src))?;
    assert_eq!(d.catalog.current(), id);
    assert_eq!(
        d.compile(&ws)?["proxy-providers"]["独立"]["url"],
        "https://provider.invalid/nodes"
    );
    assert!(!tmp.path().join("work").exists());
    assert!(d.changes.is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "requires the prepared Concord binary for config validation"]
async fn packaged_concord_accepts_generated_providers() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path().into())?;
    let (mut d, _, id) = fixture(&ws)?;
    // A MATCH-only profile never exercises Windows MMDB path handling.
    d.edit(
        &Document::GlobalRules,
        "prepend: ['GEOIP,CN,DIRECT']".into(),
    )?;
    d.edit(
        &Document::Rules(id),
        format!("prepend: ['DOMAIN,local.invalid,{GROUP}']\nappend: ['1,IP-CIDR6,2001:db8::/32,DIRECT,no-resolve,src']"),
    )?;
    for port in ["mixed-port", "port", "socks-port"] {
        d.catalog.control[port] = Value::from(0);
    }
    assert_eq!(d.catalog.core(), "concord");
    let files = CoreFiles::locate(&ws, &assets()?, &d.catalog)?;
    for smart_groups in [false, true] {
        d.catalog.app["enableSmartOverride"] = json!(smart_groups);
        let compiled = d.compile(&ws)?;
        assert_eq!(compiled["rules"][1], "GEOIP,CN,DIRECT");
        assert_eq!(
            compiled["rules"][2],
            "IP-CIDR6,2001:db8::/32,DIRECT,no-resolve,src"
        );
        files.check(&compiled).await?;
    }
    Ok(())
}
