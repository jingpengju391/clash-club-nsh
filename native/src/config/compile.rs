use super::{Document, Draft, Kind, array, parse, string, validate_profile};
use crate::storage::Workspace;
use anyhow::{Context, Result, ensure};
use ipnet::IpNet;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    time::{Duration, Instant},
};

const SMART: &str = "smart-core-override";
const EXCLUDE: &str = "route-exclude-address";

pub(crate) fn merge(target: &mut Value, patch: Value, overlay: bool) -> Result<()> {
    let Value::Object(fields) = patch else {
        anyhow::bail!("合并对象必须是映射")
    };
    if !target.is_object() {
        *target = json!({})
    }
    for (mut key, value) in fields {
        let prepend = overlay && value.is_array() && key.starts_with('+');
        let append = overlay && value.is_array() && key.ends_with('+') && !prepend;
        let replace = overlay && value.is_object() && key.ends_with('!');
        if prepend {
            key.remove(0);
        }
        if append || replace {
            key.pop();
        }
        if overlay
            && (value.is_array() || value.is_object())
            && key.starts_with('<')
            && key.ends_with('>')
        {
            key = key[1..key.len() - 1].to_owned();
        }
        let entry = &mut target[&key];
        match value {
            Value::Object(_) if !replace => merge(entry, value, overlay)?,
            Value::Array(mut list) if prepend || append => {
                if entry.is_null() {
                    *entry = Value::Array(list);
                    continue;
                }
                let existing = entry
                    .as_array_mut()
                    .with_context(|| format!("{key} 不是列表，无法追加"))?;
                if prepend {
                    list.append(existing);
                    *existing = list
                } else {
                    existing.append(&mut list)
                }
            }
            _ => *entry = value,
        }
    }
    Ok(())
}

fn run_script(script: &str, input: Option<&Value>) -> Result<Value> {
    ensure!(script.len() <= 2 * 1024 * 1024, "覆写脚本超过 2 MiB");
    let rt = rquickjs::Runtime::new().map_err(|_| anyhow::anyhow!("无法创建脚本环境"))?;
    rt.set_memory_limit(96 * 1024 * 1024);
    rt.set_max_stack_size(512 * 1024);
    let deadline = Instant::now() + Duration::from_secs(2);
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
    let ctx = rquickjs::Context::full(&rt).map_err(|_| anyhow::anyhow!("无法初始化脚本环境"))?;
    let text = ctx
        .with(|c| -> rquickjs::Result<String> {
            c.eval::<(), _>(
                "globalThis.console=Object.freeze({log(){},info(){},debug(){},warn(){},error(){}})",
            )?;
            let expr = if input.is_some() {
                "JSON.stringify(main(JSON.parse(input)))"
            } else {
                "typeof main === 'function' ? '{}' : ''"
            };
            let source = format!("(function(input){{\n{script}\n;return {expr};\n}})");
            let fun: rquickjs::Function = c.eval(source)?;
            fun.call((input.map(ToString::to_string).unwrap_or_default(),))
        })
        .map_err(|_| anyhow::anyhow!("JavaScript 覆写失败，请检查脚本、内存和执行时间"))?;
    let out: Value = serde_json::from_str(&text).context("脚本需要定义 main(config) 并返回配置")?;
    ensure!(out.is_object(), "脚本需要返回一个配置对象");
    Ok(out)
}

pub(super) fn check_script(script: &str) -> Result<()> {
    run_script(script, None).map(drop)
}

pub(super) fn validate_rules(edits: &Value) -> Result<()> {
    for key in ["prepend", "append", "delete"] {
        if let Some(list) = edits.get(key) {
            ensure!(
                list.as_array()
                    .is_some_and(|l| l.iter().all(Value::is_string)),
                "{key} 应为规则字符串列表"
            );
        }
    }
    Ok(())
}

// The editor and compiler must interpret offsets identically. An offset counts
// from the head for prepend and from the tail for append, before deletions.
pub(super) fn insert_rules<T>(
    rules: &mut Vec<T>,
    edits: &Value,
    mut make: impl FnMut(&str, bool) -> T,
) {
    for key in ["prepend", "append"] {
        let append = key == "append";
        let mut normal = vec![];
        for rule in array(edits, key) {
            let raw = rule.as_str().expect("validated rule");
            if let Some((offset, rest)) = raw.split_once(',')
                && rest.contains(',')
                && let Ok(n) = offset.trim().parse::<usize>()
            {
                let i = if append {
                    rules.len().saturating_sub(n)
                } else {
                    n.min(rules.len())
                };
                rules.insert(i, make(rest, append));
            } else {
                normal.push(make(raw, append));
            }
        }
        if append {
            rules.append(&mut normal)
        } else if !normal.is_empty() {
            normal.append(rules);
            *rules = normal
        }
    }
}

fn apply_rules(rules: &mut Vec<(Value, bool)>, edits: &Value) -> Result<()> {
    validate_rules(edits)?;
    insert_rules(rules, edits, |raw, _| (json!(raw), true));
    let deleted = super::rule_edits::deletions(edits);
    rules.retain(|(v, _)| !v.as_str().is_some_and(|s| deleted.contains(s)));
    Ok(())
}

// Both transforms put the list back. Move the existing strings and objects,
// including potentially large group memberships, instead of cloning them.
fn take_list(profile: &mut Value, key: &str) -> Vec<Value> {
    profile
        .get_mut(key)
        .and_then(Value::as_array_mut)
        .map(std::mem::take)
        .unwrap_or_default()
}

fn smart(profile: &mut Value, explicit: &[bool]) -> Result<()> {
    let mut changes = HashMap::new();
    let mut fallback = None;
    ensure!(
        profile["profile"].is_null() || profile["profile"].is_object(),
        "无效的 profile"
    );
    let mut groups = take_list(profile, "proxy-groups");
    for group in &mut groups {
        if matches!(string(group, "type"), "url-test" | "load-balance") {
            let old = string(group, "name").to_owned();
            group["type"] = json!("smart");
            let new = if old.contains("(Smart Group)") {
                old.clone()
            } else {
                format!("{old}(Smart Group)")
            };
            group["name"] = json!(new);
            changes.insert(old, new);
        }
    }
    if changes.is_empty() {
        fallback = groups
            .iter()
            .find(|g| g["type"] == "smart")
            .map(|g| string(g, "name").to_owned());
        if fallback.is_none() {
            let nodes: Vec<_> = array(profile, "proxies")
                .iter()
                .filter_map(|p| p["name"].as_str())
                .collect();
            if !nodes.is_empty() {
                let mut name = "Smart Group".to_owned();
                while groups.iter().any(|g| g["name"] == name) || nodes.contains(&name.as_str()) {
                    name.push('+')
                }
                groups.insert(0, json!({"name":name,"type":"smart","proxies":nodes}));
                fallback = Some(name);
            }
        }
    }
    for g in &mut groups {
        if let Some(nodes) = g.get_mut("proxies").and_then(Value::as_array_mut) {
            for name in nodes {
                if let Some(new) = name.as_str().and_then(|s| changes.get(s)) {
                    *name = json!(new)
                }
            }
        }
    }
    profile["proxy-groups"] = Value::Array(groups);
    if let Some(rules) = profile.get_mut("rules").and_then(Value::as_array_mut) {
        for (i, rule) in rules.iter_mut().enumerate() {
            let Some(s) = rule.as_str().filter(|s| !s.starts_with("SUB-RULE,")) else {
                continue;
            };
            // Logical conditions and regexes can contain commas. The destination
            // is the last field before optional rule flags.
            let mut fields: Vec<_> = s.split(',').map(str::trim).collect();
            let start = if fields.first() == Some(&"MATCH") {
                1
            } else {
                2
            };
            let Some(target) = fields.iter_mut().skip(start).rev().find(|s| {
                !matches!(
                    **s,
                    "no-resolve" | "src" | "prefer-ipv6" | "force-remote-dns"
                )
            }) else {
                continue;
            };
            if super::local::BUILTIN_OUTBOUNDS.contains(target) {
                continue;
            }
            // A rule override explicitly chose its target. Follow group renames,
            // but never replace that choice with the automatic Smart fallback.
            let automatic = fallback
                .as_ref()
                .filter(|_| explicit.get(i) != Some(&true) && !s.contains("(("));
            if let Some(new) = changes.get(*target).or(automatic) {
                *target = new;
                *rule = json!(fields.join(","));
            }
        }
    }
    Ok(())
}

fn exclude_proxy_servers(profile: &Value, exclude: &mut Vec<String>) {
    // Concord appends both legacy lists. Index their union for lookups, but
    // leave every explicit prefix (and any invalid input) for the core.
    let configured = exclude.iter().map(String::as_str).chain(
        ["inet4-route-exclude-address", "inet6-route-exclude-address"]
            .into_iter()
            .flat_map(|key| array(&profile["tun"], key))
            .filter_map(Value::as_str),
    );
    let covered = IpNet::aggregate(
        &configured
            .filter_map(|s| {
                let s = s.trim();
                s.parse()
                    .ok()
                    .or_else(|| s.parse::<IpAddr>().ok().map(IpNet::from))
            })
            .collect(),
    );
    let hosts = array(profile, "proxies")
        .iter()
        .filter_map(|p| {
            string(p, "server")
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .ok()
        })
        .filter(|ip| {
            let end = covered.partition_point(|net| net.network() <= *ip);
            end == 0 || !covered[end - 1].contains(ip)
        })
        .map(IpNet::from)
        .collect();
    // Only coalesce complete ranges. A gap must still go through the TUN.
    exclude.extend(
        IpNet::aggregate(&hosts)
            .into_iter()
            .map(|net| net.to_string()),
    );
}

// Concord 0.1.1 reads system DNS only as a member of the upstream list.
// Normalize before replacing the list so a subscription cannot opt a local override in.
pub(super) fn migrate_system_dns(cfg: &mut Value) {
    let Some(dns) = cfg.get_mut("dns").and_then(Value::as_object_mut) else {
        return;
    };
    if dns.shift_remove("append-system") != Some(Value::Bool(true)) {
        return;
    }
    let servers = dns.entry("nameserver").or_insert_with(|| {
        // Concord 0.1.0 defaults when the subscription omitted nameserver.
        json!(["https://doh.pub/dns-query", "tls://223.5.5.5:853"])
    });
    if servers.is_null() {
        *servers = json!([]);
    } else if servers.is_string() {
        *servers = Value::Array(vec![servers.take()]);
    }
    if let Some(list) = servers.as_array_mut()
        && !list
            .iter()
            .filter_map(Value::as_str)
            .any(|s| matches!(s.trim(), "system" | "system://"))
    {
        list.push(json!("system://"));
    }
}

fn merge_control(
    profile: &mut Value,
    mut control: Value,
    app: &Value,
    smart: bool,
    dns_guard: bool,
) -> Result<()> {
    let control_dns = app["controlDns"] == true && !dns_guard;
    let fields = control.as_object_mut().context("无效的控制配置")?;
    if !control_dns {
        fields.remove("dns");
        fields.remove("hosts");
    }
    if app["controlSniff"] != true {
        fields.remove("sniffer");
    }
    if app["useNameserverPolicy"] != true
        && let Some(dns) = control.get_mut("dns").and_then(Value::as_object_mut)
    {
        dns.shift_remove("nameserver-policy");
    }
    let mut exclude = Vec::new();
    let mut seen = HashSet::new();
    for tun in [&profile["tun"], &control["tun"]] {
        for s in array(tun, EXCLUDE)
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if seen.insert(s.to_ascii_lowercase()) {
                exclude.push(s.to_owned())
            }
        }
    }
    drop(seen);
    if let Some(tun) = control.get_mut("tun").and_then(Value::as_object_mut) {
        tun.shift_remove("stack");
        if tun.get("congestion-controller").is_some_and(Value::is_null) {
            tun.shift_remove("congestion-controller");
        }
    }
    let root = profile.as_object_mut().context("配置格式错误")?;
    for key in super::DEVICE_SECTIONS {
        root.shift_remove(key);
    }
    migrate_system_dns(profile);
    migrate_system_dns(&mut control);
    merge(profile, control, false)?;
    if smart && profile["tun"]["enable"] == true {
        exclude_proxy_servers(profile, &mut exclude);
    }
    profile["tun"][EXCLUDE] = Value::from(exclude);
    // Concord budgets the answer cache per resolver. Set the managed default
    // only after merging so even an explicit 0 (core default) survives.
    if control_dns
        && profile["dns"]["enable"] == true
        && profile["dns"].get("cache-max-size").is_none()
    {
        profile["dns"]["cache-max-size"] = json!(2048);
    }
    if !control_dns && profile["dns"]["enable"] != true {
        profile["tun"]["dns-hijack"] = json!([])
    }
    let m = profile.as_object_mut().context("配置格式错误")?;
    // The app owns one local IPC endpoint. A downloaded subscription must
    // never publish an additional API or install a web dashboard.
    for k in [
        "external-controller",
        "external-controller-unix",
        "external-controller-pipe",
        "external-controller-tls",
        "external-controller-cors",
        "external-ui",
        "external-ui-url",
        "external-doh-server",
        "secret",
    ] {
        m.shift_remove(k);
    }
    if array(profile, "lan-allowed-ips").is_empty() {
        profile
            .as_object_mut()
            .unwrap()
            .shift_remove("lan-allowed-ips");
    }
    Ok(())
}

impl Draft {
    pub(crate) fn profile(&self, ws: &Workspace, id: &str) -> Result<Value> {
        let item = self.catalog.item(Kind::Profile, id)?;
        if super::aggregate::is_aggregate(item) {
            return self.materialize(ws, &super::aggregate::sources(item)?);
        }
        let raw = self
            .file(ws, &self.catalog.path(&Document::Profile(id.to_owned()))?)?
            .context("找不到当前订阅文件")?;
        let profile = super::subscription::profile(&raw, item).context("当前订阅格式错误")?;
        validate_profile(&profile)?;
        Ok(profile)
    }

    pub fn compile(&self, ws: &Workspace) -> Result<Value> {
        self.compile_status(ws).map(|(cfg, _, _)| cfg)
    }

    pub(super) fn active_overrides(&self, id: &str) -> Result<Vec<&str>> {
        let c = &self.catalog;
        let attached = if id.is_empty() || id == "default" {
            &[][..]
        } else {
            array(c.item(Kind::Profile, id)?, "override")
        };
        let mut seen = HashSet::new();
        Ok(c.items(Kind::Override)
            .iter()
            .filter(|i| i["global"] == true)
            .map(|i| string(i, "id"))
            .chain(attached.iter().filter_map(Value::as_str))
            .filter(|ov| *ov != SMART && seen.insert(*ov))
            .collect())
    }

    pub(super) fn before_rules(&self, ws: &Workspace, id: &str) -> Result<(Value, bool)> {
        let c = &self.catalog;
        c.validate()?;
        let mut profile = if id.is_empty() || id == "default" {
            json!({"proxies":[],"proxy-groups":[],"rules":[]})
        } else {
            self.profile(ws, id)?
        };
        let guard = c.app["disableDnsOverrideGuard"] != true
            && [
                "proxy-server-nameserver",
                "proxy-server-nameserver-policy",
                "nameserver-policy",
            ]
            .iter()
            .any(|key| {
                let v = &profile["dns"][key];
                match v {
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                    Value::String(s) => !s.trim().is_empty(),
                    _ => false,
                }
            });
        for ov in self.active_overrides(id)? {
            let item = c.item(Kind::Override, ov)?;
            let path = c.path(&Document::Override(ov.to_owned()))?;
            let source = self.file(ws, &path)?.context("覆写文件不存在")?;
            if item["ext"] == "js" {
                profile = run_script(&source, Some(&profile))?
            } else {
                let mut patch = parse(&source)?;
                patch
                    .as_object_mut()
                    .unwrap()
                    .shift_remove(super::rule_edits::OVERRIDE_KEY);
                // A replacement list must not inherit the previous layer's system DNS.
                if patch["dns"].get("nameserver").is_some()
                    && let Some(dns) = profile.get_mut("dns").and_then(Value::as_object_mut)
                {
                    dns.shift_remove("append-system");
                }
                merge(&mut profile, patch, true)?;
            }
        }
        Ok((profile, guard))
    }

    pub(super) fn other_override_rules(&self, ws: &Workspace, id: &str) -> Result<Vec<Value>> {
        let bound = super::rule_edits::binding(&self.catalog, id);
        let mut edits = Vec::new();
        for ov in self.active_overrides(id)? {
            if ov == bound || self.catalog.item(Kind::Override, ov)?["ext"] == "js" {
                continue;
            }
            let path = self.catalog.path(&Document::Override(ov.to_owned()))?;
            let text = self.file(ws, &path)?.context("覆写文件不存在")?;
            if let Some(edit) = parse(&text)?.get(super::rule_edits::OVERRIDE_KEY) {
                edits.push(edit.clone());
            }
        }
        Ok(edits)
    }

    pub(crate) fn compile_status(
        &self,
        ws: &Workspace,
    ) -> Result<(Value, bool, Option<super::lan::Watch>)> {
        self.compile_runtime(ws, None)
    }

    pub(crate) fn compile_runtime(
        &self,
        ws: &Workspace,
        tun_override: Option<bool>,
    ) -> Result<(Value, bool, Option<super::lan::Watch>)> {
        let c = &self.catalog;
        let id = c.current();
        let (mut profile, guard) = self.before_rules(ws, id)?;
        let rule = if id.is_empty() { "default" } else { id };
        let mut rules = None;
        let global = self.file(ws, &c.path(&Document::GlobalRules)?)?;
        let bound = super::rule_edits::binding(c, rule);
        let local = if bound.is_empty() || self.active_overrides(rule)?.contains(&bound.as_str()) {
            self.subscription_rule_source(ws, rule)?
        } else {
            None
        };
        let mut edits = Vec::new();
        if let Some(text) = global {
            edits.push(parse(&text)?);
        }
        edits.extend(self.other_override_rules(ws, rule)?);
        if let Some(text) = local {
            edits.push(parse(&text)?);
        }
        for edit in edits {
            let entries = rules.get_or_insert_with(|| {
                take_list(&mut profile, "rules")
                    .into_iter()
                    .map(|r| (r, false))
                    .collect()
            });
            apply_rules(entries, &edit)?;
        }
        let mut explicit = vec![];
        if let Some(rules) = rules {
            let (values, flags) = rules.into_iter().unzip();
            profile["rules"] = Value::Array(values);
            explicit = flags;
        }
        let use_smart = c.app["enableSmartOverride"] != false;
        if use_smart {
            smart(&mut profile, &explicit)?
        }
        let policies = &c.app["smartPolicies"][id];
        if let Some(groups) = profile["proxy-groups"].as_array_mut() {
            for group in groups.iter_mut().filter(|g| g["type"] == "smart") {
                let policy = &policies[string(group, "name")];
                for key in ["policy-priority", "tolerance"] {
                    if !policy[key].is_null() {
                        group[key] = policy[key].clone();
                    }
                }
            }
        }
        let mut control = c.control.clone();
        if let Some(enabled) = tun_override {
            control["tun"]["enable"] = json!(enabled);
        }
        merge_control(&mut profile, control, &c.app, use_smart, guard)?;
        super::mesh::resolve(&mut profile, id)?;
        let lan = super::lan::Watch::configure(&mut profile, &c.app)?;
        Ok((profile, guard && c.app["controlDns"] == true, lan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Catalog;

    #[test]
    fn login_tun_override_never_changes_manual_preferences() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = Workspace::open(dir.path().into())?;
        let mut draft = Catalog::load(&ws)?.draft();
        draft.add(
            Kind::Profile,
            json!({"name":"demo"}),
            "rules: ['MATCH,DIRECT']".into(),
        )?;
        for saved in [true, false] {
            draft.catalog.control["tun"]["enable"] = json!(saved);
            let (cfg, _, _) = draft.compile_runtime(&ws, Some(!saved))?;
            assert_eq!(cfg["tun"]["enable"], !saved);
            assert_eq!(draft.compile(&ws)?["tun"]["enable"], saved);
        }
        Ok(())
    }

    #[test]
    fn merge_order_rules_and_exclusions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = Workspace::open(dir.path().into())?;
        let mut d = Catalog::load(&ws)?.draft();
        let id=d.add(Kind::Profile,json!({"name":"demo"}),"proxies: []\nrules: [old]\ntun:\n  route-exclude-address: [10.0.0.0/8]\nexternal-controller: '0.0.0.0:9000'\n".into())?;
        let ov = d.add(
            Kind::Override,
            json!({"name":"test","global":true,"ext":"yaml"}),
            "rules+: [second]\n+rules: [first]\ntun:\n  route-exclude-address+: [10.1.0.0/16]\n"
                .into(),
        )?;
        d.attach(&ov, &id, true)?;
        d.catalog.control["tun"][EXCLUDE] = json!(["10.0.0.0/8", "192.168.0.0/16"]);
        d.edit(
            &Document::Rules(id),
            "delete: [old]\nappend: ['1,MATCH,DIRECT']\n".into(),
        )?;
        let out = d.compile(&ws)?;
        assert_eq!(out["rules"], json!(["first", "MATCH,DIRECT", "second"]));
        assert_eq!(
            out["tun"][EXCLUDE],
            json!(["10.0.0.0/8", "10.1.0.0/16", "192.168.0.0/16"])
        );
        assert!(out.get("external-controller").is_none());
        Ok(())
    }

    #[test]
    fn smart_tun_only_adds_uncovered_proxy_addresses() -> Result<()> {
        let mut profile = json!({
            "tun": {
                "route-exclude-address": ["10.0.0.0/8", "10.1.0.0/16", "invalid"],
                "inet4-route-exclude-address": ["192.0.2.0/31"],
                "inet6-route-exclude-address": ["2001:DB8:1::/64"]
            },
            "proxies": [
                {"server":"10.2.0.1"}, {"server":"192.0.2.1"}, {"server":"192.0.2.2"},
                {"server":"192.0.2.4"}, {"server":"192.0.2.7"}, {"server":"192.0.2.6"},
                {"server":"192.0.2.5"}, {"server":"192.0.2.5"}, {"server":"proxy.test"},
                {"server":"[2001:db8:1::1]"}, {"server":"[2001:DB8::3]"},
                {"server":"2001:db8::2"}, {"server":"2001:db8::3"}, {"server":"2001:db8::9"}
            ]
        });
        let control = json!({"tun":{"enable":true, "route-exclude-address":["2001:db8::8/127"]}});
        merge_control(&mut profile, control, &json!({}), true, false)?;
        assert_eq!(
            profile["tun"][EXCLUDE],
            json!([
                "10.0.0.0/8",
                "10.1.0.0/16",
                "invalid",
                "2001:db8::8/127",
                "192.0.2.2/32",
                "192.0.2.4/30",
                "2001:db8::2/127"
            ])
        );
        assert_eq!(
            profile["tun"]["inet6-route-exclude-address"][0],
            "2001:DB8:1::/64"
        );
        Ok(())
    }

    #[test]
    fn proxy_exclusions_require_both_smart_and_tun() -> Result<()> {
        for (smart, tun) in [(true, false), (false, true), (false, false)] {
            let mut profile = json!({"proxies":[{"server":"192.0.2.1"}]});
            let control = json!({"tun":{"enable":tun, "route-exclude-address":["10.0.0.0/8"]}});
            merge_control(&mut profile, control, &json!({}), smart, false)?;
            assert_eq!(profile["tun"][EXCLUDE], json!(["10.0.0.0/8"]));
        }
        Ok(())
    }

    #[test]
    fn device_sections_come_only_from_local_control() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = Workspace::open(dir.path().into())?;
        let mut d = Catalog::load(&ws)?.draft();
        d.add(Kind::Profile, json!({"name":"foreign"}), "rules: []\nmesh: {tailscale: {enable: true, auth-key: foreign, inbound: {tcp: [8080]}}}\nmitm: {enable: true}\n".into())?;
        d.add(
            Kind::Override,
            json!({"name":"extra","global":true,"ext":"yaml"}),
            "mesh: {tailscale: {control-url: foreign, inbound: {udp: [53]}}}\nmitm!: {modules: [foreign]}\n".into(),
        )?;
        let out = d.compile(&ws)?;
        assert!(out.get("mesh").is_none() && out.get("mitm").is_none());
        d.catalog.control["mesh"] = json!({"tailscale":{"enable":true}});
        d.catalog.control["mitm"] = json!({"enable":false});
        let out = d.compile(&ws)?;
        for key in super::super::DEVICE_SECTIONS {
            assert_eq!(out[key], d.catalog.control[key]);
        }
        Ok(())
    }

    #[test]
    fn detach_does_not_create_null_references() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = Workspace::open(dir.path().into())?;
        let before = Catalog::load(&ws)?;
        let mut draft = before.draft();
        let linked = draft.add(Kind::Profile, json!({"name":"linked"}), "rules: []".into())?;
        let other = draft.add(Kind::Profile, json!({"name":"other"}), "rules: []".into())?;
        let overlay = draft.add(
            Kind::Override,
            json!({"name":"test","ext":"yaml"}),
            "rules+: ['MATCH,DIRECT']".into(),
        )?;
        draft.attach(&overlay, &linked, true)?;
        draft.remove(Kind::Override, &overlay)?;
        draft.save_indices(&before)?;
        assert!(
            draft
                .catalog
                .item(Kind::Profile, &other)?
                .get("override")
                .is_none()
        );
        assert!(array(draft.catalog.item(Kind::Profile, &linked)?, "override").is_empty());
        assert_eq!(draft.compile(&ws)?["rules"], json!([]));
        Ok(())
    }

    #[test]
    fn protects_subscription_nameservers_and_rejects_invalid_tun() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = Workspace::open(dir.path().into())?;
        let mut d = Catalog::load(&ws)?.draft();
        d.catalog.app["controlDns"] = json!(true);
        d.add(Kind::Profile,json!({"name":"dns"}),"rules: ['MATCH,DIRECT']\ndns:\n  enable: true\n  proxy-server-nameserver: [192.0.2.53]\n".into())?;
        let (protected, guard, _) = d.compile_status(&ws)?;
        assert!(guard);
        assert_eq!(protected["dns"]["proxy-server-nameserver"][0], "192.0.2.53");
        d.catalog.app["controlDns"] = json!(false);
        let (untouched, guard, _) = d.compile_status(&ws)?;
        assert!(!guard);
        assert_eq!(untouched["dns"], protected["dns"]);
        d.catalog.app["controlDns"] = json!(true);
        d.catalog.app["disableDnsOverrideGuard"] = json!(true);
        let (custom, guard, _) = d.compile_status(&ws)?;
        assert!(!guard);
        assert_eq!(
            custom["dns"]["proxy-server-nameserver"],
            d.catalog.control["dns"]["proxy-server-nameserver"]
        );
        d.catalog.control["tun"] = json!(false);
        assert!(d.compile(&ws).is_err());
        Ok(())
    }

    #[test]
    fn yaml_override_replaces_legacy_system_dns() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = Workspace::open(dir.path().into())?;
        let mut d = Catalog::load(&ws)?.draft();
        d.add(
            Kind::Profile,
            json!({"name":"dns"}),
            "rules: []\ndns: {nameserver: [192.0.2.53], append-system: true}\n".into(),
        )?;
        let ov = d.add(
            Kind::Override,
            json!({"name":"new dns","global":true,"ext":"yaml"}),
            "dns: {nameserver: [192.0.2.54]}\n".into(),
        )?;
        assert_eq!(d.compile(&ws)?["dns"]["nameserver"], json!(["192.0.2.54"]));
        d.edit(
            &Document::Override(ov),
            "dns: {nameserver: [192.0.2.54], append-system: true}\n".into(),
        )?;
        assert_eq!(
            d.compile(&ws)?["dns"]["nameserver"],
            json!(["192.0.2.54", "system://"])
        );
        Ok(())
    }

    #[test]
    fn legacy_dns_respects_list_replacement_and_subscription_guard() -> Result<()> {
        let original = json!({"dns":{"nameserver":["192.0.2.53"],"append-system":true}});
        let local = json!({"dns":{"nameserver":["192.0.2.54"]}});
        for (managed, guard) in [(false, false), (true, true), (true, false)] {
            let mut cfg = original.clone();
            merge_control(
                &mut cfg,
                local.clone(),
                &json!({"controlDns":managed}),
                false,
                guard,
            )?;
            assert!(cfg["dns"].get("append-system").is_none());
            assert_eq!(
                cfg["dns"]["nameserver"],
                if managed && !guard {
                    json!(["192.0.2.54"])
                } else {
                    json!(["192.0.2.53", "system://"])
                }
            );
        }
        for existing in ["system", "system://"] {
            let mut cfg = json!({"dns":{"append-system":true,"nameserver":[existing]}});
            migrate_system_dns(&mut cfg);
            assert_eq!(cfg["dns"]["nameserver"], json!([existing]));
        }
        let mut cfg = json!({"dns":{"append-system":true}});
        migrate_system_dns(&mut cfg);
        assert_eq!(cfg["dns"]["nameserver"][2], "system://");
        Ok(())
    }

    #[test]
    fn default_dns_budget_only_applies_to_enabled_managed_dns() -> Result<()> {
        let app = json!({"controlDns":true});
        let mut control = json!({"dns":{"enable":true}});
        let profile = json!({"dns":{"enable":true,"cache-algorithm":"arc"}});
        for (managed, guard, enabled) in [
            (false, false, true),
            (true, true, true),
            (true, false, false),
        ] {
            let mut cfg = profile.clone();
            let patch = json!({"dns":{"enable":enabled}});
            merge_control(
                &mut cfg,
                patch,
                &json!({"controlDns":managed}),
                false,
                guard,
            )?;
            assert!(cfg["dns"].get("cache-max-size").is_none());
        }
        let mut cfg = profile.clone();
        merge_control(&mut cfg, control.clone(), &app, false, false)?;
        assert_eq!(cfg["dns"]["cache-max-size"], 2048);
        assert_eq!(cfg["dns"]["cache-algorithm"], "arc");
        for size in [0, 128, 8192] {
            let mut cfg = profile.clone();
            cfg["dns"]["cache-max-size"] = json!(size);
            merge_control(&mut cfg, control.clone(), &app, false, false)?;
            assert_eq!(cfg["dns"]["cache-max-size"], size);
        }
        control["dns"]["cache-max-size"] = json!(4096);
        merge_control(&mut cfg, control, &app, false, false)?;
        assert_eq!(cfg["dns"]["cache-max-size"], 4096);
        Ok(())
    }

    #[test]
    fn scripts_are_isolated_and_require_config() -> Result<()> {
        let cfg = json!({"rules":[]});
        let result = run_script(
            "function main(c){console.log('test'); c.rules.push('MATCH,DIRECT'); return c}",
            Some(&cfg),
        )?;
        assert_eq!(result["rules"][0], "MATCH,DIRECT");
        assert!(run_script("function main(){return null}", Some(&cfg)).is_err());
        assert!(run_script("function main(c){require('fs');return c}", Some(&cfg)).is_err());
        Ok(())
    }
    #[test]
    fn smart_overrides_leave_subscription_defaults_intact() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ws = Workspace::open(dir.path().into())?;
        let mut d = Catalog::load(&ws)?.draft();
        let id=d.add(Kind::Profile,json!({"name":"demo"}),"proxy-groups: [{name: A, type: smart, proxies: [DIRECT], tolerance: 10}]\ntun: {congestion-controller: reno}\nrules: ['MATCH,A']".into())?;
        d.catalog.app["smartPolicies"][&id]["A"] =
            json!({"policy-priority":"DIRECT:2","tolerance":35});
        let cfg = d.compile(&ws)?;
        assert_eq!(cfg["proxy-groups"][0]["tolerance"], 35);
        assert_eq!(cfg["proxy-groups"][0]["policy-priority"], "DIRECT:2");
        assert!(cfg["proxy-groups"][0].get("uselightgbm").is_none());
        assert_eq!(cfg["tun"]["congestion-controller"], "reno");
        d.catalog.app["smartPolicies"][&id]["A"] = Value::Null;
        d.catalog.control["tun"]["congestion-controller"] = json!("bbr");
        let cfg = d.compile(&ws)?;
        assert_eq!(cfg["proxy-groups"][0]["tolerance"], 10);
        assert_eq!(cfg["tun"]["congestion-controller"], "bbr");
        Ok(())
    }

    #[test]
    fn smart_updates_names_and_references() -> Result<()> {
        let mut profile = json!({"proxy-groups":[{"name":"A","type":"url-test"},{"name":"B","type":"select","proxies":["A"]}],"rules":["MATCH,A","MATCH,DIRECT"]});
        smart(&mut profile, &[])?;
        assert_eq!(profile["proxy-groups"][1]["proxies"][0], "A(Smart Group)");
        assert_eq!(
            profile["rules"],
            json!(["MATCH,A(Smart Group)", "MATCH,DIRECT"])
        );
        Ok(())
    }

    #[test]
    fn smart_fallback_preserves_builtin_policies() -> Result<()> {
        let mut profile = json!({"proxy-groups":[{"name":"A","type":"smart"}],"rules":["DOMAIN,mesh.example,TAILSCALE","DOMAIN,pass.example,PASS-RULE","MATCH,other"]});
        smart(&mut profile, &[])?;
        assert_eq!(
            profile["rules"],
            json!([
                "DOMAIN,mesh.example,TAILSCALE",
                "DOMAIN,pass.example,PASS-RULE",
                "MATCH,A"
            ])
        );
        Ok(())
    }
}
