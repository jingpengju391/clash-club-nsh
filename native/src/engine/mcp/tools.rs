use super::{Bridge, Call, Error, Reply, Service};
use crate::{
    config::{Kind, string, wireguard},
    engine::{
        api::Api,
        events::{Action, Change},
    },
};
use serde_json::{Value, json};

fn done() -> Reply {
    Ok(json!({"success":true}))
}

fn pagination(args: &Value) -> (usize, usize) {
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = args["limit"].as_u64().unwrap_or(50) as usize;
    (offset, limit)
}

pub(super) fn page(args: &Value, values: impl Iterator<Item = Value>) -> Value {
    let (offset, limit) = pagination(args);
    let (min, max) = values.size_hint();
    if Some(min) == max {
        let items: Vec<_> = values.skip(offset).take(limit).collect();
        return json!({"items":items,"total":min,"nextOffset":(min>offset+limit).then_some(offset+limit)});
    }
    let mut total = 0;
    let mut items = vec![];
    for value in values {
        if (offset..offset + limit).contains(&total) {
            items.push(value)
        }
        total += 1;
    }
    json!({"items":items,"total":total,"nextOffset":(total>offset+limit).then_some(offset+limit)})
}

fn scalar(v: &Value) -> Value {
    if v.is_object() || v.is_array() {
        Value::Null
    } else {
        v.clone()
    }
}

impl Bridge {
    fn summary(&self, item: &Value) -> Value {
        json!({"id":string(item,"id"),"name":string(item,"name"),"type":string(item,"type"),
            "updated":scalar(&item["updated"]),"autoUpdate":scalar(&item["autoUpdate"]),
            "interval":scalar(&item["interval"]),"managedByPlugin":item["pluginId"].is_string(),
            "revision":self.revision("profile",item)})
    }
}

fn wg(args: &Value) -> Result<(String, wireguard::Fields), Error> {
    let (fallback, fields) = if let Some(text) = args["config"].as_str() {
        wireguard::parse(text).map_err(|_| Error::Validation)?
    } else {
        (
            "WireGuard".to_owned(),
            serde_json::from_value(args["fields"].clone()).map_err(|_| Error::Invalid)?,
        )
    };
    let name = args["name"].as_str().unwrap_or(&fallback).trim().to_owned();
    if name.contains(',') || name.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    fields.generate(&name).map_err(|_| Error::Validation)?;
    Ok((name, fields))
}

impl Service {
    pub(super) async fn describe(&self, call: &Call) -> Result<String, Error> {
        let mut fields = call.args.clone();
        let map = fields.as_object_mut().ok_or(Error::Invalid)?;
        map.shift_remove("revision");
        if call.tool.name == "import_wireguard_override" {
            let (name, _) = wg(&call.args)?;
            map.shift_remove("config");
            map.shift_remove("fields");
            map.insert("name".into(), json!(name));
        }
        if call.tool.name == "set_rule_enabled" {
            let (rules, rev) = self.runtime_rules().await?;
            if rev != call.args["revision"] {
                return Err(Error::Conflict);
            }
            let target = rules
                .iter()
                .find(|r| r["index"] == call.args["index"])
                .ok_or(Error::NotFound)?;
            map.insert("rule".into(), target.clone());
        }
        if let Some(patch) = fields.get_mut("patch").and_then(Value::as_object_mut) {
            for key in ["uuid", "password"] {
                if let Some(value) = patch.get_mut(key) {
                    *value = json!("[已隐藏]")
                }
            }
        }
        let text = if fields == json!({}) {
            String::new()
        } else {
            fields.to_string()
        };
        Ok(format!(
            "{}    ·    {}\n{}",
            call.tool.description, call.tool.name, text
        ))
    }

    fn live(&self) -> Result<&Api, Error> {
        self.api().map_err(|_| Error::Core)
    }

    async fn runtime_rules(&self) -> Result<(Vec<Value>, String), Error> {
        let response = self.live()?.rules().await.map_err(|_| Error::Core)?;
        let rules = response
            .iter()
            .enumerate()
            .map(|(i, r)| {
                json!({
                    "index":r.index.unwrap_or(i),"type":r.kind,"payload":r.payload,
                    "proxy":r.proxy,"disabled":r.is_disabled()
                })
            })
            .collect();
        let value = Value::Array(rules);
        let rev = self.mcp.revision(self.catalog.current(), &value);
        let Value::Array(rules) = value else {
            unreachable!()
        };
        Ok((rules, rev))
    }

    async fn operation(&mut self, action: Action) -> Reply {
        self.handle(action).await.map_err(|_| Error::Backend)?;
        done()
    }

    pub(super) async fn perform(&mut self, call: &Call) -> Reply {
        let name = call.tool.name;
        let a = &call.args;
        let id = string(a, "profileId");
        let c = &self.catalog;
        let group = string(a, "group");
        let proxy = string(a, "proxy");
        let item = if !id.is_empty() {
            Some(c.item(Kind::Profile, id).map_err(|_| Error::NotFound)?)
        } else {
            None
        };
        match name {
            "get_state" => Ok(json!({
                "appVersion":env!("CLASH_CLUB_VERSION"),"coreRunning":self.process.is_some(),
                "core":c.core(),"mode":c.control["mode"],"tunEnabled":self.listening() && c.control["tun"]["enable"]==true,
                "systemProxyEnabled":self.proxy.is_some(),
                "currentProfile":c.item(Kind::Profile,c.current()).ok().map(|p|self.mcp.summary(p)),
                "permissions":{"allowWrites":c.app["mcpAllowWrites"]==true,
                    "localConfirmationRequired":c.app["mcpAutoApprove"]!=true || c.app["mcpAllowWrites"]!=true}
            })),
            "list_profiles" => Ok(page(
                a,
                c.items(Kind::Profile).iter().map(|p| self.mcp.summary(p)),
            )),
            "get_core_version" => {
                let core = self.process.as_ref().ok_or(Error::Core)?;
                Ok(json!({"version":core.version,"meta":true}))
            }
            "list_proxy_groups"
            | "list_group_members"
            | "test_proxy_delay"
            | "select_proxy"
            | "reset_proxy_selection" => {
                let process = self.process.as_mut().ok_or(Error::Core)?;
                let api = &process.api;
                let proxies = match name {
                    "list_proxy_groups" | "list_group_members" => process
                        .pages
                        .read(api, process.selection_seq)
                        .await
                        .map_err(|_| Error::Core)?,
                    _ => std::sync::Arc::new(api.topology().await.map_err(|_| Error::Core)?),
                };
                if name == "list_proxy_groups" {
                    return Ok(page(a,proxies.proxies.iter().filter(|(_,g)| !g.all.is_empty()).map(|(key,g)|json!({
                        "name":key,"type":g.kind,"selected":g.now,"memberCount":g.all.len(),"hidden":g.hidden
                    }))));
                }
                let target = proxies
                    .proxies
                    .get(group)
                    .filter(|p| !p.all.is_empty())
                    .ok_or(Error::NotFound)?;
                if name == "list_group_members" {
                    let (offset, limit) = pagination(a);
                    let members = target.all.get(offset..).unwrap_or_default();
                    let states = api
                        .member_states(&members[..limit.min(members.len())])
                        .await
                        .map_err(|_| Error::Core)?;
                    return Ok(page(
                        a,
                        target.all.iter().map(|n| {
                            let p = proxies.proxies.get(n);
                            let state = states.get(n);
                            json!({"name":n,"type":p.map(|p|&p.kind),"alive":state.map(|s|s.0),
                            "delay":state.and_then(|s|s.1)})
                        }),
                    ));
                }
                if name == "reset_proxy_selection" {
                    return self.operation(Action::Unfix(group.into())).await;
                }
                if !target.all.iter().any(|n| n == proxy) {
                    return Err(Error::Invalid);
                }
                if name == "select_proxy" {
                    return self
                        .operation(Action::SelectProxy(group.into(), proxy.into()))
                        .await;
                }
                let url = c.app["delayTestUrl"]
                    .as_str()
                    .unwrap_or("https://www.gstatic.com/generate_204");
                let ms = c.app["delayTestTimeout"].as_u64().unwrap_or(8000);
                let delay = self
                    .live()?
                    .test_delay(proxy, url, ms)
                    .await
                    .map_err(|_| Error::Network)?;
                Ok(json!({"delay":delay}))
            }
            "list_rules" | "set_rule_enabled" => {
                let (rules, revision) = self.runtime_rules().await?;
                if name == "list_rules" {
                    let mut result = page(a, rules.into_iter());
                    result["revision"] = json!(revision);
                    return Ok(result);
                }
                if a["revision"] != revision {
                    return Err(Error::Conflict);
                }
                if !rules.iter().any(|r| r["index"] == a["index"]) {
                    return Err(Error::NotFound);
                }
                self.operation(Action::ToggleRule(
                    a["index"].as_u64().unwrap() as usize,
                    a["enabled"] != true,
                ))
                .await
            }
            "list_providers" | "update_provider" => {
                let kind = if a["kind"] == "proxy" {
                    "proxies"
                } else {
                    "rules"
                };
                let mut providers = self
                    .live()?
                    .providers(kind == "proxies")
                    .await
                    .map_err(|_| Error::Core)?;
                providers.retain(|p| p.kind == kind);
                if name == "update_provider" {
                    let key = string(a, "name");
                    if !providers.iter().any(|p| p.name == key) {
                        return Err(Error::NotFound);
                    }
                    return self
                        .operation(Action::UpdateProvider(kind.into(), key.into()))
                        .await;
                }
                Ok(page(
                    a,
                    providers.iter().map(|p| {
                        json!({
                            "name":p.name,"type":if kind=="proxies" {"Proxy"} else {"Rule"},
                            "vehicleType":p.driver,"updatedAt":p.updated,"count":p.count
                        })
                    }),
                ))
            }
            "close_connections" => {
                let api = self.live()?;
                if group.is_empty() {
                    return self.operation(Action::Close(None)).await;
                }
                if !api
                    .topology()
                    .await
                    .map_err(|_| Error::Core)?
                    .proxies
                    .get(group)
                    .is_some_and(|g| !g.all.is_empty())
                {
                    return Err(Error::NotFound);
                }
                api.close_group(group).await.map_err(|_| Error::Backend)?;
                done()
            }
            "select_profile" => self
                .change(Change::SelectProfile(id.into()))
                .await
                .map(|_| json!({"success":true}))
                .map_err(|_| Error::Validation),
            "update_profile" => {
                let item = item.ok_or(Error::NotFound)?;
                if item["type"] != "remote" || item["pluginId"].is_string() {
                    return Err(Error::Invalid);
                }
                if item["useProxy"] == true && !self.mixed_available() {
                    return Err(Error::Core);
                }
                let mut dl =
                    crate::config::subscription::Download::fetch(c, Kind::Profile, item.clone())
                        .await
                        .map_err(|_| Error::Network)?;
                let mut draft = c.draft();
                self.convert_profile(&mut dl.item, &mut dl.text)
                    .await
                    .map_err(|_| Error::Validation)?;
                dl.apply(&mut draft, Kind::Profile)
                    .map_err(|_| Error::Validation)?;
                self.apply(draft, c.current() == id)
                    .await
                    .map_err(|_| Error::Validation)?;
                done()
            }
            "set_proxy_mode" => self
                .change(Change::Set(json!({"mode":a["mode"]})))
                .await
                .map(|_| json!({"success":true}))
                .map_err(|_| Error::Validation),
            "restart_core" => self.operation(Action::Restart).await,
            "reload_config" => self.operation(Action::Reload).await,
            "edit_profile" => {
                let item = item.ok_or(Error::NotFound)?;
                if a["revision"] != self.mcp.revision("profile", item) {
                    return Err(Error::Conflict);
                }
                let patch = a["patch"].as_object().ok_or(Error::Invalid)?;
                if (item["type"] != "remote" || item["pluginId"].is_string())
                    && patch.keys().any(|k| k != "name")
                {
                    return Err(Error::Invalid);
                }
                let mut draft = c.draft();
                let next = draft
                    .catalog
                    .item_mut(Kind::Profile, id)
                    .map_err(|_| Error::NotFound)?;
                for (key, value) in patch {
                    next[key] = value.clone()
                }
                let revision = self.mcp.revision("profile", next);
                self.apply(draft, false)
                    .await
                    .map_err(|_| Error::Validation)?;
                Ok(json!({"revision":revision}))
            }
            "import_wireguard_override" => {
                let (name, fields) = wg(a)?;
                let mut draft = c.draft();
                let global = a["global"] == true;
                let profile = a["profileId"].as_str();
                let key = fields
                    .import(&mut draft, &name, global, profile)
                    .map_err(|_| Error::Validation)?;
                self.apply(draft, false)
                    .await
                    .map_err(|_| Error::Validation)?;
                let mut result = json!({"id":key,"name":name,"global":global});
                if let Some(id) = profile {
                    result["profileId"] = json!(id)
                }
                Ok(result)
            }
            _ => self.local(call).await,
        }
    }
}
