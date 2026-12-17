use super::{Catalog, array, string, valid_name};
use anyhow::{Context, Result, ensure};
use reqwest::header::HeaderValue;
use serde_json::{Value, json};

pub(crate) const DEFAULT: &str = concat!(
    "mihomo.party/v",
    env!("CLASH_CLUB_VERSION"),
    " (clash.meta)"
);
pub(crate) const BUILT_INS: [(&str, &str); 2] =
    [("clash-party", "Clash Party"), ("flclash", "FlClash")];

pub(crate) fn saved(app: &Value) -> &[Value] {
    array(app, "userAgentPresets")
}

pub(crate) fn preset<'a>(app: &'a Value, id: &str) -> Option<&'a Value> {
    saved(app).iter().find(|entry| string(entry, "id") == id)
}

fn value(app: &Value, id: &str) -> Option<String> {
    match id {
        "clash-party" => Some(DEFAULT.into()),
        // FlClash 0.9.6 uses its app version, clash-verge, and the OS name.
        "flclash" => Some(format!(
            "FlClash/v0.9.6 clash-verge Platform/{}",
            std::env::consts::OS
        )),
        "" => None,
        _ => preset(app, id).and_then(|entry| nonempty(entry, "value")),
    }
}

fn nonempty(entry: &Value, key: &str) -> Option<String> {
    let text = string(entry, key);
    (!text.is_empty()).then(|| text.to_owned())
}

pub(crate) fn selected(app: &Value) -> &str {
    match string(app, "userAgentPreset") {
        "" if !string(app, "userAgent").is_empty() => "legacy",
        "" => "auto",
        id => id,
    }
}

pub(crate) fn effective(catalog: &Catalog, item: &Value) -> Option<String> {
    let app = &catalog.app;
    value(app, string(item, "userAgentPreset"))
        .or_else(|| nonempty(item, "userAgent"))
        .or_else(|| match selected(app) {
            "auto" => None,
            id => value(app, id).or_else(|| nonempty(app, "userAgent")),
        })
}

pub(crate) fn save(app: &mut Value, id: Option<&str>, name: &str, value: &str) -> Result<()> {
    let name = valid_name(name)?;
    let value = value.trim();
    ensure!(
        !value.is_empty()
            && HeaderValue::from_str(value).is_ok_and(|header| header.to_str().is_ok()),
        "请输入有效的 User-Agent 请求头"
    );
    let mut entries = saved(app).to_vec();
    if let Some(id) = id {
        let entry = entries
            .iter_mut()
            .find(|entry| string(entry, "id") == id)
            .context("此 User-Agent 预设已不存在")?;
        entry["name"] = json!(name);
        entry["value"] = json!(value);
    } else {
        entries.push(json!({"id":uuid::Uuid::new_v4().to_string(),"name":name,"value":value}));
    }
    app["userAgentPresets"] = json!(entries);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_presets_follow_edits_and_subscription_override() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let workspace = crate::storage::Workspace::open(dir.path().into())?;
        let mut c = Catalog::load(&workspace)?;
        c.app["userAgent"] = json!("Legacy-Agent");
        assert_eq!(effective(&c, &Value::Null).as_deref(), Some("Legacy-Agent"));
        save(&mut c.app, None, "Example", "First-Agent")?;
        let id = string(&saved(&c.app)[0], "id").to_owned();
        c.app["userAgentPreset"] = json!(id);
        assert_eq!(effective(&c, &Value::Null).as_deref(), Some("First-Agent"));
        assert_eq!(
            effective(&c, &json!({"userAgent":"Per-Subscription"})).as_deref(),
            Some("Per-Subscription")
        );
        save(&mut c.app, Some(&id), "Updated", "Second-Agent")?;
        c.app["userAgentPreset"] = json!("auto");
        assert_eq!(effective(&c, &Value::Null), None);
        assert_eq!(
            effective(&c, &json!({"userAgentPreset":id})).as_deref(),
            Some("Second-Agent")
        );
        assert!(
            effective(&c, &json!({"userAgentPreset":"flclash"}))
                .is_some_and(|ua| ua.starts_with("FlClash/"))
        );
        assert!(save(&mut c.app, None, "Invalid", "Line\nBreak").is_err());
        assert_eq!(saved(&c.app).len(), 1);
        Ok(())
    }
}
