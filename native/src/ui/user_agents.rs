use super::*;
use crate::config::user_agent;

fn name(app: &Value, id: &str) -> String {
    if let Some((_, name)) = user_agent::BUILT_INS
        .into_iter()
        .find(|(key, _)| *key == id)
    {
        return name.into();
    }
    match id {
        "legacy" => "原有自定义值".into(),
        "auto" => "自动（Clash Party）".into(),
        _ => user_agent::preset(app, id)
            .map_or("预设不可用", |entry| string(entry, "name"))
            .into(),
    }
}

pub(super) fn settings(s: State) -> View {
    let expanded = signal(false);
    section("订阅下载")
        .child(setting(
            "默认 User-Agent",
            "单个订阅可覆盖此设置",
            row()
                .child(secondary(move || {
                    s.config()
                        .map_or_else(String::new, |c| name(&c.app, user_agent::selected(&c.app)))
                }))
                .child(disclosure(
                    "管理 User-Agent",
                    move || expanded.get(),
                    move || expanded.update(|open| *open = !*open),
                )),
        ))
        .child(when(
            move || expanded.get(),
            move || {
                dynamic(move || {
                    let Some(c) = s.config() else { return view() };
                    let pick = |id: &str, title: &str| {
                        let key = stored(id.to_owned());
                        chip(
                            title,
                            move || {
                                s.config().is_some_and(|c| {
                                    key.with(|id| user_agent::selected(&c.app) == id)
                                })
                            },
                            move || {
                                s.change(Change::Settings(json!({"userAgentPreset":key.get()})))
                            },
                        )
                    };
                    let mut built_ins = row()
                        .flex_wrap()
                        .child(pick("auto", "自动（Clash Party）"))
                        .children(user_agent::BUILT_INS.map(|(id, name)| pick(id, name)));
                    if !string(&c.app, "userAgent").is_empty() {
                        built_ins = built_ins.child(pick("legacy", "原有自定义值"));
                    }
                    view()
                        .gap_3()
                        .child(built_ins)
                        .children(user_agent::saved(&c.app).iter().map(|entry| {
                            let id = string(entry, "id").to_owned();
                            let name = string(entry, "name");
                            row()
                                .flex_wrap()
                                .child(pick(&id, name))
                                .child(
                                    secondary(string(entry, "value").to_owned())
                                        .flex_1()
                                        .truncate(),
                                )
                                .child(
                                    button("编辑", move || {
                                        s.panel.set(Some(Panel::UserAgent(Some(id.clone()))))
                                    })
                                    .label(format!("编辑 User-Agent {name}")),
                                )
                        }))
                        .child(row().child(button("新增 User-Agent", move || {
                            s.panel.set(Some(Panel::UserAgent(None)))
                        })))
                })
            },
        ))
}

pub(super) fn editor(s: State, id: Option<String>) -> View {
    let config = s.config().unwrap();
    let entry = id
        .as_deref()
        .and_then(|id| user_agent::preset(&config.app, id));
    let name = signal(entry.map_or("", |entry| string(entry, "name")).to_owned());
    let value = signal(entry.map_or("", |entry| string(entry, "value")).to_owned());
    let title = if id.is_some() {
        "编辑 User-Agent"
    } else {
        "新增 User-Agent"
    };
    forms::content(
        s,
        title,
        forms::submit(s, "保存", move || {
            s.change(Change::UserAgentPreset {
                id: id.clone(),
                name: name.get_untracked(),
                value: value.get_untracked(),
            })
        }),
        card()
            .child(field("预设名称", "例如供应商名称", name, false))
            .child(field("User-Agent", "例如 Mihomo", value, false)),
    )
}

pub(super) fn source_field(s: State, preset: Signal<String>, agent: Signal<String>) -> View {
    let expanded = signal(false);
    let pick = move |id: &str, title: &str| {
        let key = stored(id.to_owned());
        chip(
            title,
            move || preset.with(|current| key.with(|id| current == id)),
            move || {
                preset.set(key.get());
                expanded.set(false);
            },
        )
    };
    view()
        .gap_2()
        .child(
            row()
                .child(secondary(move || {
                    let id = preset.get();
                    if id.is_empty() {
                        "订阅 User-Agent".into()
                    } else {
                        s.config().map_or_else(String::new, |c| {
                            format!("订阅 User-Agent · {}", name(&c.app, &id))
                        })
                    }
                }))
                .child(disclosure(
                    "选择预设",
                    move || expanded.get(),
                    move || expanded.update(|open| *open = !*open),
                )),
        )
        .child(when(
            move || expanded.get(),
            move || {
                dynamic(move || {
                    let Some(c) = s.config() else { return view() };
                    row()
                        .flex_wrap()
                        .child(pick("", "输入或沿用应用设置"))
                        .children(user_agent::BUILT_INS.map(|(id, name)| pick(id, name)))
                        .children(
                            user_agent::saved(&c.app)
                                .iter()
                                .map(|entry| pick(string(entry, "id"), string(entry, "name"))),
                        )
                })
            },
        ))
        .child(when(
            move || preset.with(String::is_empty),
            move || input_box("User-Agent", "自定义，留空沿用应用设置", agent, false),
        ))
}
