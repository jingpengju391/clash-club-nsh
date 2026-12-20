//! Only project display fields. A subscription must never supply a live
//! selection, fixed node, health check or delay history.
use super::{API_LIMIT, Proxies, Proxy, Rule, Value};
use crate::config::{
    aggregate::{filters, matches_any},
    array,
    local::{Form, Section},
    string,
};
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet};

impl Rule {
    // Use the same rule syntax as the local editor. Bound the work even for
    // very large subscriptions, but leave room for the final catch-all rule.
    pub(crate) fn preview(config: &Value) -> std::sync::Arc<[Self]> {
        let rules = array(config, "rules");
        let mut rows = Vec::with_capacity(3);
        let first = rules.iter().enumerate().take(32);
        let last = rules
            .iter()
            .enumerate()
            .next_back()
            .filter(|(i, _)| *i >= 32);
        for (index, raw) in first.chain(last) {
            let Some(text) = raw.as_str().filter(|s| s.len() <= 512) else {
                continue;
            };
            if text.chars().any(char::is_control) {
                continue;
            }
            let Ok(rule) = Form::open(Section::Rules, Some(raw)) else {
                continue;
            };
            let catch_all = rule.kind == "MATCH";
            if matches!(rule.kind.as_str(), "" | "AND" | "OR" | "NOT" | "SUB-RULE")
                || rule.pattern.contains(',')
                || catch_all != rule.pattern.is_empty()
                || rule.target.is_empty()
            {
                continue;
            }
            if rows.len() == 3 {
                if !catch_all {
                    continue;
                }
                rows.pop();
            }
            rows.push(Self {
                kind: rule.kind,
                payload: rule.pattern,
                proxy: rule.target,
                index: Some(index),
                ..Default::default()
            });
            if catch_all {
                break;
            }
        }
        rows.into()
    }
}

fn node(item: &Value) -> Proxy {
    Proxy {
        kind: string(item, "type").into(),
        udp: item["udp"] == true,
        hidden: item["hidden"] == true,
        ..Default::default()
    }
}

fn matcher(config: &Value) -> Result<impl Fn(&str) -> Result<bool>> {
    let include = filters(string(config, "filter"), "保留")?;
    let exclude = filters(string(config, "exclude-filter"), "排除")?;
    Ok(move |name: &str| {
        Ok((include.is_empty() || matches_any(&include, name)?) && !matches_any(&exclude, name)?)
    })
}

impl Proxies {
    pub fn preview(config: &Value) -> Result<Self> {
        let mut result = Self::default();
        let mut nodes = Vec::new();
        let mut order = Vec::new();
        let mut providers = HashMap::new();
        // Bound expansion when many groups include the same large set.
        let mut remaining = API_LIMIT;
        let mut account = |bytes: usize| -> Result<()> {
            ensure!(
                bytes + size_of::<String>() <= remaining,
                "代理组过大，无法预览全部节点"
            );
            remaining -= bytes + size_of::<String>();
            Ok(())
        };
        for item in array(config, "proxies") {
            let name = string(item, "name");
            if !name.is_empty() {
                nodes.push(name);
                result.proxies.insert(name.into(), node(item));
            }
        }
        let sources = config["proxy-providers"].as_object();
        for (id, source) in sources.into_iter().flatten() {
            let edits = &source["override"];
            // File and HTTP providers, and complex renames, need Concord.
            if source["type"] != "inline"
                || !edits["proxy-name"].is_null()
                || !source["exclude-type"].is_null()
            {
                continue;
            }
            let prefix = string(edits, "additional-prefix");
            let suffix = string(edits, "additional-suffix");
            let matches = matcher(source)?;
            let mut names = Vec::new();
            for item in array(source, "payload") {
                let name = string(item, "name");
                if name.is_empty() || !matches(name)? {
                    continue;
                }
                account(prefix.len() + name.len() + suffix.len())?;
                let name = format!("{prefix}{name}{suffix}");
                result
                    .proxies
                    .entry(name.clone())
                    .or_insert_with(|| node(item));
                names.push(name);
            }
            providers.insert(id.as_str(), names);
        }
        for item in array(config, "proxy-groups") {
            let name = string(item, "name");
            if name.is_empty() {
                continue;
            }
            let mut group = node(item);
            let mut seen = HashSet::new();
            let mut add = |member: &str| -> Result<()> {
                if !member.is_empty() && !seen.contains(member) {
                    account(member.len())?;
                    seen.insert(member.to_owned());
                    group.all.push(member.to_owned());
                }
                Ok(())
            };
            for member in array(item, "proxies").iter().filter_map(Value::as_str) {
                add(member)?;
            }
            let matches = matcher(item)?;
            if item["include-all"] == true || item["include-all-proxies"] == true {
                for &member in &nodes {
                    if matches(member)? {
                        add(member)?;
                    }
                }
            }
            let all_sources = item["include-all"] == true || item["include-all-providers"] == true;
            for id in array(item, "use").iter().filter_map(Value::as_str).chain(
                sources
                    .filter(|_| all_sources)
                    .into_iter()
                    .flat_map(|s| s.keys().map(String::as_str)),
            ) {
                if let Some(members) = providers.get(id) {
                    for member in members {
                        if matches(member)? {
                            add(member)?;
                        }
                    }
                } else {
                    group.pending_members = true;
                }
            }
            order.push(name.to_string());
            result.proxies.insert(name.into(), group);
        }
        if !nodes.is_empty() && !result.proxies.contains_key("GLOBAL") {
            let all = order
                .iter()
                .cloned()
                .chain(nodes.into_iter().map(str::to_owned))
                .collect();
            result.proxies.insert(
                "GLOBAL".into(),
                Proxy {
                    kind: "select".into(),
                    all,
                    ..Default::default()
                },
            );
            order.push("GLOBAL".into());
        }
        result.preview_order = Some(order);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rule_preview_preserves_real_targets_and_skips_ambiguous_rows() {
        assert!(Rule::preview(&json!({})).is_empty());
        let rows = Rule::preview(
            &json!({"rules": [null, "malformed", "DOMAIN,,REJECT", "MATCH,",
            "AND,((NETWORK,TCP),(DST-PORT,443)),DIRECT", "SUB-RULE,(NETWORK,TCP),nested",
            "IP-CIDR, 192.0.2.0/24, DIRECT, no-resolve", "RULE-SET,ads,REJECT,src,no-resolve",
            "MATCH,自动选择", "MATCH,unreachable"]}),
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].payload, "192.0.2.0/24");
        assert_eq!(rows[0].proxy, "DIRECT");
        assert_eq!(rows[1].proxy, "REJECT");
        assert_eq!(rows[2].proxy, "自动选择");
    }

    #[test]
    fn rule_preview_keeps_the_last_match_in_large_subscriptions() {
        let mut rules = vec![json!("DOMAIN-SUFFIX,example.org,DIRECT"); 1000];
        rules.push(json!("MATCH,Proxy"));
        let rows = Rule::preview(&json!({"rules": rules}));
        assert_eq!(
            rows.iter().map(|r| r.index.unwrap()).collect::<Vec<_>>(),
            [0, 1, 1000]
        );
        assert_eq!(rows[2].kind, "MATCH");
        assert_eq!(rows[2].proxy, "Proxy");
    }
}
